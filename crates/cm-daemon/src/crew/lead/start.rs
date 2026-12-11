//! Taking a goal up: pick the lead, give it the goal's folder, decide how its Claude Code comes
//! to the conversation ([`super::plan`]) and start it through the chat engine with the lead's
//! tools and instructions. What goes in first waits on disk until Claude Code took it.

use std::sync::Arc;

use cm_chat::conversation::PersonMessages;
use cm_model::InstanceId;
use cm_proto::{
    ApiError, CrewGoalState, CrewGoalWaitReason, CrewGoalWaiting, CrewMember, TeamLeadChange,
    TeamMemberName,
};
use jiff::Timestamp;
use tokio::time::Instant;

use super::code_mode::CodeMode;
use super::pending::{Anew, Handover, Queued, Stood};
use super::pick::{Choice, Lead, Order, Wanted, named};
use super::plan::Plan;
use super::run::handover_delay;
use super::sending::Sent;
use super::{Leads, Slot, account, lock, prompt, share};
use crate::chat::runners::{LaunchChoice, OwnServer, OwnedLaunch, RunnerConfig};
use crate::chat::{Live, TeamStart};
use crate::chat_host::ChatViewerSeat;
use crate::crew::lead_port::{LeadGoal, LeadGrant, LeadUpdate};
use crate::daemon::Daemon;
use crate::team::SubSessionGuard;

/// A run under way.
pub(super) struct Started {
    pub(super) live: Arc<Live>,
    /// When its take-up began.
    pub(super) began: Instant,
    pub(super) lead: Lead,
    pub(super) code_mode: CodeMode,
    /// Its hold on the lead's tools.
    pub(super) _grant: LeadGrant,
    /// Keeps the host's own idle stop away: the goal's idle rule is the run's.
    pub(super) _seat: ChatViewerSeat,
    pub(super) _counted: SubSessionGuard,
    /// What waited that went into the conversation's queue.
    pub(super) sent: Vec<Sent>,
    /// Its instructions hold the conversion's note.
    pub(super) has_note: bool,
}

pub(super) enum TakeUp {
    Started(Box<Started>),
    Waiting(Option<Timestamp>),
    /// The goal is gone or archived, or the daemon stops.
    Over,
}

/// How many leads one take-up tries before it waits.
const MAX_TRIES: usize = 8;

/// Why a lead could not take the goal up.
enum Failed {
    /// Its folder could not be given to it; said with what to do.
    Folder(share::Why),
    Start(ApiError),
}

impl Leads {
    pub(super) async fn take_up(
        &self,
        daemon: &Arc<Daemon>,
        slot: &Slot,
        handover: Option<&Handover>,
    ) -> TakeUp {
        let Some(goal) = self.core.goal(&slot.goal) else {
            return TakeUp::Over;
        };
        if goal.is_archived || daemon.shutdown.is_cancelled() {
            return TakeUp::Over;
        }
        if self.core.is_paused() {
            return self.wait_paused(slot, handover).await;
        }
        let cards = self.core.leads(&goal.project);
        // A folder the project no longer has is given to nobody.
        let folders = self.core.folders(&goal.project);
        let wanted = Wanted {
            goal: &goal,
            folders: &folders,
        };
        let mut order = first_order(&goal, handover);
        let mut refused: Option<(Lead, share::Why)> = None;
        for _ in 0..MAX_TRIES {
            let lead = match self.choose(daemon, slot, &wanted, &cards, &order).await {
                Choice::Take(lead) => lead,
                Choice::Wait(mut waiting) => {
                    if let Some((lead, why)) = refused {
                        waiting = CrewGoalWaiting {
                            reason: CrewGoalWaitReason::FolderNotShared,
                            worker: Some(lead.named()),
                            until: waiting.until,
                            detail: Some(why.words),
                            why: why.why,
                            short: None,
                            wider: waiting.wider,
                        };
                    }
                    return self.wait_for_lead(slot, handover, waiting).await;
                }
            };
            let short = self.waits_for_memory(daemon, slot, &lead, handover).await;
            if let Some(short) = short {
                return self.wait_for_memory(slot, handover, &lead, short).await;
            }
            self.update(
                &goal.id,
                LeadUpdate {
                    state: Some(CrewGoalState::Starting),
                    waiting: Some(None),
                    ..LeadUpdate::default()
                },
            )
            .await;
            let failed = match self
                .launch(daemon, slot, &wanted, &cards, &lead, handover)
                .await
            {
                Ok(started) => return TakeUp::Started(Box::new(started)),
                Err(failed) => failed,
            };
            slot.set_running(None);
            let now = Timestamp::now();
            order = Order::After(lead.account);
            match failed {
                Failed::Folder(why) => {
                    tracing::warn!(goal = goal.id, instance = %lead.account, "a goal's folder could not be shared with its lead");
                    self.book.unavailable(
                        account::key(daemon, &lead),
                        Some(why.words.clone()),
                        now,
                    );
                    refused = Some((lead, why));
                }
                Failed::Start(error) => {
                    tracing::warn!(goal = goal.id, instance = %lead.account, code = %error.code, "a lead could not start a goal's conversation");
                    self.book
                        .unavailable(account::key(daemon, &lead), Some(error.message), now);
                }
            }
        }
        TakeUp::Waiting(None)
    }

    async fn launch(
        &self,
        daemon: &Arc<Daemon>,
        slot: &Slot,
        wanted: &Wanted<'_>,
        cards: &[CrewMember],
        lead: &Lead,
        handover: Option<&Handover>,
    ) -> Result<Started, Failed> {
        let goal = wanted.goal;
        let began = Instant::now();
        share::give(daemon, lead.account, goal, wanted.folders)
            .await
            .map_err(Failed::Folder)?;
        let mut plan = self.plan(daemon, goal, lead, handover).await;
        // A brief with the handover page holds them already.
        if !plan
            .pending
            .line
            .as_deref()
            .is_some_and(prompt::holds_given)
        {
            plan.open = self.core.open_items(&goal.id).await;
        }
        let session = plan.start.session().to_owned();
        // Hidden before it starts, so that no list ever shows it.
        self.owned
            .goal_session(daemon, &self.folder, &goal.id, &session)
            .await;
        let grant = self.core.grant(&goal.id, lead.account, &session);
        let code_mode = self.code_mode(daemon, slot, lead.account, &session).await;
        let live = daemon
            .chat
            .start_for_team(TeamStart {
                instance: lead.account,
                folder: goal.folder.clone(),
                team: goal.project.clone(),
                goal: goal.id.clone(),
                config: self.config(daemon, goal, lead, &plan, &grant, code_mode),
            })
            .await
            .map_err(Failed::Start)?;
        // Kept before anything goes in: the run may end before its Claude Code took it. What
        // the person said meanwhile stays behind it.
        let kept = plan.pending.clone();
        let said_before = plan.said;
        let is_new = !plan.start.is_resumed();
        self.change_pending(&goal.id, move |pending| {
            let meanwhile: Vec<Queued> = pending.queued.drain(..).skip(said_before).collect();
            let is_held = pending.is_held;
            // A new conversation is what was asked for; one resumed leaves the asking.
            let anew = pending.anew.filter(|_| !is_new);
            let record = pending.record.take().filter(|_| !is_new);
            *pending = kept;
            pending.is_held = is_held;
            pending.anew = anew;
            pending.record = record;
            pending.carry(meanwhile);
            pending.stood = Some(Stood::Running);
            pending.handover = None;
        })
        .await;
        let seat = live.host.chat_viewer();
        let counted = account::count_run(daemon, lead.account);
        slot.set_running(Some(lead.clone()));
        *lock(&slot.waiting) = None;
        *lock(&slot.is_menu_told) = false;
        let change = self
            .lead_change(daemon, goal, cards, lead, handover, &plan)
            .await;
        self.update(
            &goal.id,
            LeadUpdate {
                state: Some(CrewGoalState::Starting),
                waiting: Some(None),
                session: Some(session),
                lead: Some(lead.account),
                chat: Some(Some(live.chat())),
                host: Some(Some(live.host.id.clone())),
                menu_since: Some(None),
                delay: Some(handover.map(handover_delay)),
                // A new conversation's record starts small.
                record: is_new.then_some(None),
                title: None,
                waiting_messages: None,
                news_waits: None,
                lead_change: change,
            },
        )
        .await;
        let is_resumed = plan.start.is_resumed();
        let has_note = plan.pending.note.is_some();
        let sent = self.send_first(daemon, goal, &live, plan).await;
        tracing::info!(goal = goal.id, instance = %lead.account, resumed = is_resumed, "a lead took a goal up");
        Ok(Started {
            live,
            began,
            lead: lead.clone(),
            code_mode,
            _grant: grant,
            _seat: seat,
            _counted: counted,
            sent,
            has_note,
        })
    }

    /// Read at every start, so that the next lead runs on its own card's choices, and a change
    /// applies from the next time the conversation's program starts.
    fn config(
        &self,
        daemon: &Daemon,
        goal: &LeadGoal,
        lead: &Lead,
        plan: &Plan,
        grant: &LeadGrant,
        code_mode: CodeMode,
    ) -> RunnerConfig {
        let mode = account::mode(daemon, lead.account);
        let mut config = RunnerConfig::new(
            plan.start.clone(),
            LaunchChoice {
                mode: Some(mode.mode),
                model: lead.model.clone(),
                effort: lead.effort.clone(),
                worktree: None,
                engine: lead.engine,
                last_engine: None,
            },
        );
        config.title.clone_from(&goal.title);
        config.owned = Some(OwnedLaunch {
            server: OwnServer::Lead(grant.server.clone()),
            instructions: prompt::instructions(&prompt::About {
                name: &lead.name,
                goal: &goal.id,
                title: &goal.title,
                brief: &self.core.brief(&goal.id),
                handbook: &self.core.handbook(&goal.project),
                note: plan.pending.note.as_deref(),
                open: &plan.open,
                language: self.core.language(),
                board: self.core.board_mode(&goal.project),
                has_verifiers: self.core.has_verifiers(&goal.project),
            }),
            env: code_mode.env(),
            person: PersonMessages::AtOnce,
            ready_within: self.timing().ready,
            fallback_mode: mode.fallback,
        });
        config
    }

    /// The change of leads this take-up is, if it is one.
    async fn lead_change(
        &self,
        daemon: &Daemon,
        goal: &LeadGoal,
        cards: &[CrewMember],
        lead: &Lead,
        handover: Option<&Handover>,
        plan: &Plan,
    ) -> Option<TeamLeadChange> {
        let left = handover.and_then(|handover| handover.from.as_ref());
        let is_change = match goal.lead {
            Some(previous) => previous != lead.account,
            None => left.is_some(),
        };
        let is_context_lost = plan.is_context_lost;
        if !is_change && !is_context_lost {
            return None;
        }
        let from = match (goal.lead, left) {
            (Some(previous), Some(left)) if left.account == previous => {
                Some(named(previous, left.name.clone()))
            }
            (Some(previous), _) => Some(lead_name(daemon, cards, previous).await),
            (None, left) => left.map(|left| named(left.account, left.name.clone())),
        };
        let cause = handover
            .and_then(|handover| handover.cause)
            .or_else(|| plan.anew.map(Anew::cause));
        tracing::info!(goal = goal.id, instance = %lead.account, ?cause, context_lost = is_context_lost, "a goal's main conversation changed leads");
        Some(TeamLeadChange {
            from,
            to: lead.named(),
            cause,
            context_lost: is_context_lost,
            at: Timestamp::now(),
        })
    }
}

/// The goal stays with the lead that ran it, unless it moves on from one (to the card a switch
/// planned ahead chose); one that never ran goes to the card the person asked for first.
fn first_order(goal: &LeadGoal, handover: Option<&Handover>) -> Order {
    if let Some(handover) = handover
        && let Some(from) = &handover.from
    {
        return match &handover.to {
            _ if handover.is_anew() => Order::From(from.account),
            Some(card) => Order::To(card.clone(), from.account),
            None => Order::After(from.account),
        };
    }
    match (goal.lead, &goal.wanted) {
        (Some(lead), _) => Order::From(lead),
        (None, Some(card)) => Order::Card(card.clone()),
        (None, None) => Order::First,
    }
}

/// What a card calls account `id`, else the account's own name.
async fn lead_name(daemon: &Daemon, cards: &[CrewMember], id: InstanceId) -> TeamMemberName {
    let card = cards
        .iter()
        .filter_map(Lead::of)
        .find(|lead| lead.account == id);
    if let Some(lead) = card {
        return lead.named();
    }
    let name = crate::resolve::instance(daemon, &id.to_string())
        .await
        .map(|instance| instance.name.as_str().to_owned())
        .unwrap_or_default();
    named(id, name)
}
