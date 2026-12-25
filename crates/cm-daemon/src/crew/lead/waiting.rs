//! A goal that waits for a lead, and what it says meanwhile: why, whom it waits for and until
//! when, as far as that is known.

use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    CrewGoalState, CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting, CrewWaitingMessage,
    MAX_CREW_WAITING_CHARS,
};
use jiff::{SignedDuration, Timestamp};

use super::files;
use super::pending::{self, Handover, Pictures, Queued, Stood, What};
use super::pick::Lead;
use super::prompt::is_opened;
use super::run::not_running;
use super::start::TakeUp;
use super::{Leads, Slot, account, lock};
use crate::chat::handle::ClaudeStuck;
use crate::crew::engine::program_name;
use crate::crew::lead_port::LeadUpdate;
use crate::mcp::session::CREW_LIMIT;

/// The goal's first message, among those that wait.
pub(super) const FIRST: &str = "first";

/// What starts a lead again whose Claude Code could not get going, beside someone opening the
/// goal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Again {
    /// This long from now.
    In(Duration),
    /// Its account, which stopped, running again.
    OnceUp,
    Never,
}

fn shown(key: &str, text: &str, pictures: &Pictures, at: Timestamp) -> CrewWaitingMessage {
    CrewWaitingMessage {
        key: key.to_owned(),
        text: text.chars().take(MAX_CREW_WAITING_CHARS).collect(),
        images: u32::try_from(pictures.ids.len()).unwrap_or(u32::MAX),
        at,
    }
}

impl Leads {
    /// The goal says what the person said to it that is in no conversation yet; `going` is on
    /// its way into one.
    pub(super) async fn tell_waiting(&self, goal: &str, going: &[&What]) {
        let (folder, id) = (self.folder.clone(), goal.to_owned());
        let Ok((first, kept)) = tokio::task::spawn_blocking(move || {
            (files::first_at(&folder, &id), pending::read(&folder, &id))
        })
        .await
        else {
            return;
        };
        // A brief another goal's lead wrote is not the person's.
        let first = first
            .filter(|(text, _)| !going.contains(&&What::First) && !is_opened(text))
            .map(|(text, at)| shown(FIRST, &text, &kept.first, at));
        let is_going = |key: &str| {
            let is_it = |what: &&&What| matches!(what, What::Said(going) if going == key);
            going.iter().any(|what| is_it(&what))
        };
        let rest = kept.queued.iter().filter(|queued| !is_going(&queued.key));
        let rest = rest.map(|queued| {
            let Queued {
                key,
                text,
                pictures,
                at,
            } = queued;
            shown(key, text, pictures, *at)
        });
        let waiting: Vec<CrewWaitingMessage> = first.into_iter().chain(rest).collect();
        {
            let mut told = lock(&self.told_waiting);
            let before = told.get(goal);
            if before.map_or(waiting.is_empty(), |before| *before == waiting) {
                return;
            }
            told.insert(goal.to_owned(), waiting.clone());
        }
        let update = LeadUpdate {
            waiting_messages: Some(waiting),
            ..LeadUpdate::default()
        };
        self.update(goal, update).await;
    }

    /// The goal waits as `waiting` says, without one for the person, who stopped it; told only
    /// when that changed.
    pub(super) async fn wait_for_lead(
        &self,
        slot: &Slot,
        handover: Option<&Handover>,
        waiting: Option<CrewGoalWaiting>,
    ) -> TakeUp {
        let until = waiting.as_ref().and_then(|waiting| waiting.until);
        slot.set_running(None);
        {
            let mut told = lock(&slot.waiting);
            if told.as_ref() == Some(&waiting) {
                return TakeUp::Waiting(until);
            }
            *told = Some(waiting.clone());
        }
        let reason = waiting.as_ref().map(|waiting| waiting.reason);
        tracing::info!(goal = slot.goal, ?reason, "a goal waits for a lead");
        self.keep_stood(&slot.goal, Stood::Waiting, handover.cloned())
            .await;
        self.tell_waiting(&slot.goal, &[]).await;
        let update = LeadUpdate {
            state: Some(CrewGoalState::Waiting),
            waiting: Some(waiting),
            ..not_running()
        };
        self.update(&slot.goal, update).await;
        TakeUp::Waiting(until)
    }

    /// What starts `lead` again, whose Claude Code could not get going (`stuck`, and how long it
    /// had) now the `tries`th time in a row.
    pub(super) async fn starts_again(
        &self,
        lead: &Lead,
        (stuck, had): (ClaudeStuck, Duration),
        tries: u32,
    ) -> Again {
        let had = match stuck {
            ClaudeStuck::NotReady => had,
            // Its tools had longer, and only a busy Linux needs that.
            ClaudeStuck::NoTools => had + CREW_LIMIT,
            ClaudeStuck::TrustPrompt | ClaudeStuck::CodeMode => return Again::Never,
        };
        if !self.is_off(lead.account)
            && let Some(wait) = self.core.starts_again_in(lead.account, had, tries).await
        {
            return Again::In(wait);
        }
        // It may have stopped while its Linux was asked.
        if self.is_off(lead.account) {
            Again::OnceUp
        } else {
            Again::Never
        }
    }

    /// Whether `account`'s Linux stops now, or has.
    pub(super) fn is_off(&self, account: InstanceId) -> bool {
        let daemon = self.daemon.upgrade();
        daemon.is_some_and(|daemon| account::is_stopping(&daemon, account))
    }

    /// Whether `account`'s Linux runs, or never will again: then another lead may take the goal.
    pub(super) fn is_back(&self, account: InstanceId) -> bool {
        self.daemon.upgrade().is_some_and(|daemon| {
            account::is_up(&daemon, account) || account::is_gone(&daemon, account)
        })
    }

    /// The goal waits after `lead`'s Claude Code could not get going (`stuck`, and how long it
    /// had), until someone opens it again, or `again` starts it.
    pub(super) async fn wait_not_ready(
        &self,
        slot: &Slot,
        lead: &Lead,
        unfinished: Option<&Handover>,
        (stuck, had): (ClaudeStuck, Duration),
        again: Again,
    ) {
        let (why, detail) = match stuck {
            _ if again == Again::OnceUp => (
                CrewGoalWaitWhy::RecordsAccountStopped,
                format!(
                    "{} does not run; opening the goal starts it, and the goal goes on by itself \
                     once it runs",
                    lead.worker_name
                ),
            ),
            ClaudeStuck::TrustPrompt => (
                CrewGoalWaitWhy::TrustPrompt,
                format!(
                    "{}'s Claude Code asks whether to trust the goal's folder in a way Claude \
                 Manager could not answer; open the goal to try again",
                    lead.worker_name
                ),
            ),
            ClaudeStuck::CodeMode => (
                CrewGoalWaitWhy::CodeMode,
                format!(
                    "{}'s Claude Code asks whether to turn on Code Mode; answer it once in a \
                 conversation of that account, then open the goal",
                    lead.worker_name
                ),
            ),
            ClaudeStuck::NoTools => (
                CrewGoalWaitWhy::TimedOut,
                format!(
                    "{}'s {} was not started, as its tools did not get ready; {}",
                    lead.worker_name,
                    program_name(lead.provider),
                    match again {
                        Again::In(_) => "it is tried again by itself",
                        Again::OnceUp | Again::Never => "open the goal to try again",
                    }
                ),
            ),
            ClaudeStuck::NotReady => (
                CrewGoalWaitWhy::TimedOut,
                format!(
                    "{}'s Claude Code did not get ready within {} seconds of starting; {}",
                    lead.worker_name,
                    had.as_secs(),
                    match again {
                        Again::In(_) => "its Linux is busy, and it is tried again by itself",
                        Again::OnceUp | Again::Never => "open the goal to try again",
                    }
                ),
            ),
        };
        let waiting = CrewGoalWaiting {
            reason: CrewGoalWaitReason::ClaudeNotReady,
            worker: Some(lead.named()),
            until: match again {
                Again::In(wait) => SignedDuration::try_from(wait)
                    .ok()
                    .and_then(|wait| Timestamp::now().checked_add(wait).ok()),
                Again::OnceUp | Again::Never => None,
            },
            detail: Some(detail),
            why: Some(why),
            short: None,
            wider: None,
        };
        self.wait_for_lead(slot, unfinished, Some(waiting)).await;
    }

    /// The person stopped the goal, which nothing runs: no lead takes it up until they say
    /// something to it, open it or start something in it. What waits for it stays.
    pub(super) async fn wait_stopped(&self, slot: &Slot, handover: Option<&Handover>) -> TakeUp {
        slot.persons_is_over();
        self.tell_news_waits(&slot.goal).await;
        self.wait_for_lead(slot, handover, None).await
    }

    /// All 協作 work is paused: no lead takes the goal up.
    pub(super) async fn wait_paused(&self, slot: &Slot, handover: Option<&Handover>) -> TakeUp {
        let waiting = CrewGoalWaiting {
            reason: CrewGoalWaitReason::Paused,
            worker: None,
            until: None,
            detail: None,
            why: None,
            short: None,
            wider: None,
        };
        // A pause ends when the person says so: nothing to look at before.
        self.wait_for_lead(slot, handover, Some(waiting)).await;
        TakeUp::Waiting(None::<Timestamp>)
    }
}
