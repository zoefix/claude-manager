//! How a run ends, and whether the goal moves on to another lead.

use std::time::Duration;

use cm_model::Provider;
use cm_proto::{ApiError, ChatHostEndedBy, CrewProblem, ErrorCode, TeamHandoverCause};
use jiff::Timestamp;
use tokio::time::Instant;

use super::super::MOUNT;
use super::super::account;
use super::super::code_mode::{self, Refused};
use super::super::limits::{self, Trouble};
use super::super::pending::{Anew, Handover, Pending};
use super::super::pick::Lead;
use super::{Follow, LOOK_AGAIN, Next, SLOW_START};
use crate::chat::handle::ClaudeStuck;
use crate::chat::{Records, Sight, records_in, says_gone, sight};
use crate::chat_host::MOUNT_WAIT;
use crate::codex::CodexAccounts;
use crate::crew::engine::{Failure, is_org_settings};
use crate::daemon::Daemon;
use crate::engines::standing::problem_of;
use crate::mcp::session::is_tools_late;

/// How long a look for a goal's record may take: folders that do not answer cannot be mounted
/// either.
const ANSWER: Duration = Duration::from_secs(2);

// In a Linux that just opened a goal leaves its start before that gives the mount up.
const _: () = assert!(
    SLOW_START.as_secs() + MOUNT.as_secs() + LOOK_AGAIN.as_secs() + ANSWER.as_secs()
        < MOUNT_WAIT.as_secs()
);

impl Follow<'_> {
    /// What the next lead takes the goal on with, a turn cut short before included (`again`);
    /// what the person stopped stays as it is. A switch planned ahead that anything else comes
    /// before still passes on what it has (`planned`).
    pub(super) fn handover(&self, cause: TeamHandoverCause, is_interrupted: bool) -> Handover {
        let mut handover = Handover {
            from: Some(self.started.lead.left()),
            cause: Some(cause),
            is_interrupted: is_interrupted || self.is_cut_short(),
            unanswered: self.unanswered.clone(),
            note: None,
            to: None,
            passed: Vec::new(),
        };
        if let Some(planned) = &self.planned {
            planned.pass_on(&mut handover, &self.started.lead.name);
        }
        handover.is_interrupted &= !self.leads.guard.is_held(&self.slot.goal);
        handover
    }

    /// The run ends and the next lead takes the goal.
    pub(super) async fn hand_over(&self, cause: TeamHandoverCause, is_interrupted: bool) -> Next {
        self.hand_over_as(self.handover(cause, is_interrupted))
            .await
    }

    /// The run ends and `handover` takes the goal on.
    pub(super) async fn hand_over_as(&self, handover: Handover) -> Next {
        self.keep_note(&handover).await;
        self.carry_waiting().await;
        self.end().await;
        Next::Switch(handover)
    }

    /// What the lead wrote for the next one, kept with the goal's notes.
    pub(super) async fn keep_note(&self, handover: &Handover) {
        if let Some(note) = &handover.note {
            self.leads.keep_note(&self.slot.goal, note.clone()).await;
        }
    }

    /// Its Claude Code could not get going by itself (`chat::runner::lead_start`), or its Codex got
    /// no tools: the run ends, what waited goes along with a turn that was cut short, and the goal
    /// waits (`run`).
    pub(super) async fn not_ready(&self, stuck: ClaudeStuck) -> Next {
        tracing::warn!(goal = self.slot.goal, instance = %self.started.lead.account, provider = ?self.started.lead.provider, ?stuck, "a goal's lead did not get going");
        self.carry_waiting().await;
        self.end().await;
        if self.close_after_turn {
            return Next::Idle;
        }
        Next::NotReady {
            lead: self.started.lead.clone(),
            stuck,
            ready_within: self.started.ready_within,
            session: self.chat.session.clone(),
            unfinished: self.unfinished(),
        }
    }

    /// Its Claude Code is not started before its account's conversations are in place
    /// (`chat_host::opening`). Once that takes long the goal waits for them, as one taken up
    /// meanwhile does (`missing`), with no seat held: the same lead goes on when they are there.
    /// Codex keeps its own in its account, where they are once that runs.
    pub(super) async fn leave_for_records(&mut self, daemon: &Daemon) -> Option<Next> {
        let account = match self.started.lead.provider {
            Provider::Claude => self.started.lead.account,
            Provider::Codex => return None,
        };
        let timing = self.leads.timing();
        let patience = match records_in(daemon, account) {
            Records::Moving if self.started.is_resumed => timing.records,
            Records::Apart if self.started.is_resumed => timing.mount,
            _ => {
                self.awaits_records = None;
                return None;
            }
        };
        let since = *self.awaits_records.get_or_insert_with(Instant::now);
        if since.elapsed() < patience || !self.is_record_to_come(daemon).await {
            return None;
        }
        tracing::info!(goal = self.slot.goal, instance = %account, "a goal waits for its lead's conversations, which are not in place yet");
        Some(self.leave_start().await)
    }

    /// Whether its Claude Code is still getting going, so that nothing went in yet.
    pub(super) fn is_starting(&self) -> bool {
        !self.went_live && !self.started.live.runner.status().borrow().is_linked
    }

    /// The run ends before its Claude Code got going, and the goal is taken up again as it was:
    /// one the person stopped then waits for them, with all that waited to go in.
    pub(super) async fn leave_start(&mut self) -> Next {
        self.carry_waiting().await;
        self.end().await;
        Next::Again(self.started.handover.take())
    }

    /// The person stops the goal before its lead got going: a turn that one was to go on with is
    /// stopped too. A change of leads stays as it was.
    pub(super) async fn stop_start(&mut self) -> Next {
        let handover = self.started.handover.as_ref();
        if handover.is_none_or(|handover| handover.from.is_none()) {
            self.started.handover = None;
            self.leads
                .change_pending(&self.slot.goal, Pending::stop_going_on)
                .await;
        }
        self.leave_start().await
    }

    /// Whether its Claude Code would now go on without all of its conversation. One that only
    /// its Linux may have is for Claude Code to look for.
    async fn is_record_to_come(&self, daemon: &Daemon) -> bool {
        let look = sight(daemon, self.started.lead.account, &self.chat.session);
        let seen = tokio::time::timeout(ANSWER, look).await;
        matches!(seen, Ok(Sight::NotYet) | Err(_))
    }

    /// Whose limits and troubles its lead's are.
    pub(super) fn key(&self) -> limits::Key {
        let lead = &self.started.lead;
        match self.daemon() {
            Some(daemon) => account::key(&daemon, lead),
            None => (lead.account, lead.provider, false),
        }
    }

    /// What a turn that ended on `failure` says, if anything a change of leads cares about, and
    /// until when: as its own words say, else the usage readings.
    pub(super) fn trouble_of(&self, failure: &Failure) -> Option<(Trouble, Option<Timestamp>)> {
        let account = self.started.lead.account;
        match self.started.lead.provider {
            Provider::Claude => {
                let trouble = limits::trouble(&failure.words)?;
                let now = Timestamp::now();
                let read = || {
                    // The account's readings are Claude Code's own sign-in's.
                    let (.., is_second) = self.key();
                    if is_second {
                        return None;
                    }
                    account::limited_until(self.daemon()?.as_ref(), account, now)
                };
                let until = match trouble {
                    Trouble::Limit(_) => limits::reset_of(&failure.words, now).or_else(read),
                    Trouble::SignedOut => None,
                };
                Some((trouble, until))
            }
            Provider::Codex => {
                let daemon = self.daemon();
                let quota = daemon.and_then(|daemon| daemon.codex.quota(account));
                limits::of_codex(failure, quota.as_ref())
            }
        }
    }

    /// Its lead cannot go on for `trouble`, which is over at `until` as far as that is known:
    /// goals pass it over meanwhile, and the workers say so.
    pub(super) fn pass_over(&self, trouble: Trouble, until: Option<Timestamp>) {
        let lead = &self.started.lead;
        let problem = (trouble == Trouble::SignedOut).then_some(CrewProblem::SignedOut);
        self.leads
            .core
            .observed(&lead.worker(), lead.engine, until, problem);
        self.leads
            .book
            .ran_into(self.key(), trouble, until, Timestamp::now());
        tracing::info!(goal = self.slot.goal, instance = %lead.account, provider = ?lead.provider, cause = ?trouble.cause(), "a goal's lead cannot go on; the next one takes over");
    }

    /// The lead reached a limit or its sign-in ended: the next lead takes the conversation
    /// over at once, the person being right there.
    pub(super) async fn ran_into(&self, trouble: Trouble, until: Option<Timestamp>) -> Next {
        self.pass_over(trouble, until);
        self.hand_over(trouble.cause(), true).await
    }

    /// Code Mode kept its Claude Code from getting going: once more the other way round, then
    /// the next lead, with the program's own words.
    pub(super) async fn refused(
        &mut self,
        stuck: Option<ClaudeStuck>,
        words: Option<&str>,
    ) -> Option<Next> {
        let words = code_mode::keeps(stuck, words)?;
        let lead = self.started.lead.clone();
        let tried = self.started.code_mode;
        tracing::info!(goal = self.slot.goal, instance = %lead.account, is_on = tried.is_on, is_second = tried.is_second, "Code Mode kept a goal's conversation from starting");
        self.carry_waiting().await;
        self.end().await;
        match code_mode::refused(&self.slot, lead.account, &lead.worker_name, tried, words) {
            Refused::Again => Some(Next::Again(self.started.handover.take())),
            Refused::Over(words) => {
                self.leads.book.refused(self.key(), words, Timestamp::now());
                Some(Next::Switch(
                    self.handover(TeamHandoverCause::Unavailable, false),
                ))
            }
        }
    }

    pub(super) async fn turn_over(&mut self) -> Option<Next> {
        if self.close_after_turn {
            self.carry_waiting().await;
            self.end().await;
            return Some(Next::Idle);
        }
        let cause = self
            .leave_after_turn
            .or(self.anew_after_turn.map(Anew::cause));
        match cause {
            Some(cause) => Some(self.hand_over(cause, false).await),
            // A switch planned ahead goes once nothing is under way.
            None => self.go_ahead().await,
        }
    }

    /// Whether the account or the daemon stops: the program ends with it, which is no reason
    /// to move the goal.
    pub(super) fn is_stopping(&self, daemon: &Daemon) -> bool {
        let tap = self.started.live.host.tap.subscribe().borrow().clone();
        let is_host_told = tap.is_account_stopping
            || matches!(
                tap.ended,
                Some(ChatHostEndedBy::InstanceStopping | ChatHostEndedBy::DaemonRestarted)
            );
        daemon.shutdown.is_cancelled()
            || is_host_told
            || account::is_stopping(daemon, self.started.lead.account)
    }

    /// The conversation ended with its account or the daemon: it waits on its lead, and its news
    /// until that account runs again.
    pub(super) fn ended_with_account(&self) -> Next {
        tracing::info!(goal = self.slot.goal, instance = %self.started.lead.account, "a goal's conversation ended with its account or the daemon; it waits on its lead");
        if let Some(news) = self.leads.core.news(&self.slot.goal) {
            self.leads.guard.park(&self.slot.goal, news.ids);
        }
        Next::Idle
    }

    /// The program ended without the daemon ending it.
    pub(super) async fn ended_by_itself(&mut self) -> Next {
        // What it gave out before it ended first: the person's words a turn answered there stay
        // behind. The runner gives out each step's events before it tells of a later step
        // (`chat::runner::apply`), so those of every step before its end are all here.
        if let Some(next) = self.take_in_given().await {
            return next;
        }
        match self.started.lead.provider {
            Provider::Claude => self.claude_ended().await,
            Provider::Codex => self.codex_ended().await,
        }
    }

    /// Only a sign-in that ended moves the goal on, and a program that never got going (its
    /// account could not run it); else it waits idle on this lead.
    async fn claude_ended(&mut self) -> Next {
        let was_on = self.is_turn_on;
        let (account, worker) = (self.started.lead.account, self.started.lead.worker());
        let Some(daemon) = self.daemon() else {
            return Next::End;
        };
        let (last_words, is_cleared) = {
            let status = self.started.live.runner.status();
            let now = status.borrow();
            (now.last_words.clone(), now.is_cleared)
        };
        let failure = self.started.live.host.terminal_failure();
        self.follow_clear(is_cleared).await;
        if !self.went_live
            && !self.is_stopping(&daemon)
            && let Some(next) = self.refused(None, last_words.as_deref()).await
        {
            return next;
        }
        // No other lead would have them sooner.
        if failure.as_ref().is_some_and(is_tools_late) && !self.is_stopping(&daemon) {
            return self.not_ready(ClaudeStuck::NoTools).await;
        }
        self.carry_waiting().await;
        self.end().await;
        if self.is_stopping(&daemon) {
            return self.ended_with_account();
        }
        let refused = self
            .started
            .live
            .runner
            .status()
            .borrow()
            .refused
            .and_then(problem_of);
        let engine = self.started.lead.engine;
        if let Some(problem) = refused.or_else(|| account::trouble(&daemon, &self.started.lead)) {
            self.leads
                .core
                .observed(&worker, engine, None, Some(problem));
            let handover = self.handover(TeamHandoverCause::SignInEnded, was_on);
            self.keep_note(&handover).await;
            return Next::Switch(handover);
        }
        if !self.went_live
            && self
                .is_its_own_trouble(last_words.as_deref(), failure.as_ref())
                .await
        {
            return Next::Again(self.started.handover.take());
        }
        if !self.went_live {
            // No conversation of the account gets going without them, nor does a task of its.
            if last_words.as_deref().is_some_and(is_org_settings) {
                let problem = Some(CrewProblem::OrgSettings);
                self.leads.core.observed(&worker, engine, None, problem);
            }
            self.leads
                .book
                .unavailable(self.key(), last_words, Timestamp::now());
            tracing::warn!(goal = self.slot.goal, instance = %account, "a goal's conversation ended before it got going");
            return Next::Switch(self.handover(TeamHandoverCause::Unavailable, false));
        }
        if was_on {
            tracing::warn!(goal = self.slot.goal, instance = %account, "a goal's conversation ended during a turn; it waits on its lead");
        }
        Next::Idle
    }

    /// Whether the conversation itself kept its Claude Code from going on, not the lead's account,
    /// which the project's other goals go on with: its record is gone or not in place yet
    /// (`missing` decides what comes), or too large.
    async fn is_its_own_trouble(&self, words: Option<&str>, failure: Option<&ApiError>) -> bool {
        if !self.started.is_resumed {
            return false;
        }
        if failure.is_some_and(|failure| failure.code == ErrorCode::ConversationsNotMounted) {
            return true;
        }
        let (goal, session) = (&self.slot.goal, &self.chat.session);
        if words.is_some_and(|words| says_gone(words, session)) {
            tracing::warn!(goal, instance = %self.started.lead.account, "Claude Code found no record of a goal's conversation");
            self.slot.found_no_record(session);
            return true;
        }
        let lead = &self.started.lead;
        self.leads.leave_too_large(goal, lead, session).await
    }

    /// Whether its lead may still run it.
    pub(super) async fn recheck(&mut self) -> Option<Next> {
        let daemon = self.daemon()?;
        if self.leads.core.goal(&self.slot.goal).is_none() {
            self.end().await;
            return Some(Next::End);
        }
        let worker = self.started.lead.worker();
        let cards = self.leads.core.leads(&self.slot.project);
        let own: Vec<Lead> = cards
            .iter()
            .filter_map(Lead::of)
            .filter(|lead| lead.worker() == worker)
            .collect();
        // Its own card, else another lead card of the same worker.
        let lead = own
            .iter()
            .find(|lead| lead.card == self.started.lead.card)
            .or_else(|| own.first());
        let judged = lead.unwrap_or(&self.started.lead);
        let engine = judged.engine;
        let problem = account::trouble(&daemon, judged);
        let is_out = account::is_lead_gone(&daemon, judged) || problem.is_some();
        let cause = match lead {
            None => TeamHandoverCause::MemberRemoved,
            Some(lead) if lead.is_held => TeamHandoverCause::MemberHeld,
            Some(lead) if is_out => match (lead.provider, problem) {
                (Provider::Codex, Some(CrewProblem::ProgramMissing)) => {
                    TeamHandoverCause::Unavailable
                }
                (Provider::Claude | Provider::Codex, _) => TeamHandoverCause::SignInEnded,
            },
            Some(lead) => {
                self.leave_after_turn = None;
                if *lead != self.started.lead {
                    self.started.lead = lead.clone();
                    self.slot.set_running(Some(lead.clone()));
                }
                return None;
            }
        };
        let is_of_the_card = matches!(
            cause,
            TeamHandoverCause::MemberRemoved | TeamHandoverCause::MemberHeld
        );
        if self.is_turn_on && is_of_the_card {
            self.leave_after_turn = Some(cause);
            return None;
        }
        tracing::info!(goal = self.slot.goal, instance = %self.started.lead.account, ?cause, "a goal's lead may not run it any more");
        if is_out {
            let problem = problem.unwrap_or(CrewProblem::SignedOut);
            self.leads
                .core
                .observed(&worker, engine, None, Some(problem));
        }
        Some(self.hand_over(cause, self.is_turn_on).await)
    }
}
