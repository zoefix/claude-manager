//! Taking a goal up: pick the lead, give it the goal's folder, decide how its program comes to
//! the conversation ([`super::plan`]) and start it through the chat engine with the lead's
//! tools and instructions. What goes in first waits on disk until that program took it.

use std::sync::Arc;
use std::time::Duration;

use cm_chat::conversation::PersonMessages;
use cm_model::Provider;
use cm_proto::{
    ApiError, CrewGoalState, CrewGoalWaitReason, CrewGoalWaiting, CrewMember, TeamLeadChange,
    TeamMemberName, TeamMemberRef,
};
use jiff::Timestamp;
use tokio::time::Instant;

use super::code_mode::CodeMode;
use super::missing::Record;
use super::pending::{Anew, Handover, Left, Pending, Queued, Stood};
use super::pick::{Choice, Lead, Order, Wanted};
use super::plan::Plan;
use super::run::{handover_delay, starting};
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
    /// It takes up a conversation that ran before.
    pub(super) is_resumed: bool,
    /// How long its program may take to get going.
    pub(super) ready_within: Duration,
    /// The change of leads it began with, for one more take-up should it not get going.
    pub(super) handover: Option<Handover>,
}

pub(super) enum TakeUp {
    Started(Box<Started>),
    Waiting(Option<Timestamp>),
    /// The goal is gone or archived, or the daemon stops.
    Over,
}

/// How many leads one take-up tries before it waits.
const MAX_TRIES: usize = 8;
/// Without it Claude Code's list of sessions (`←` on an empty prompt, `/bg`) moves the
/// conversation on to another id and leaves the terminal at the list, with sessions of its own
/// that take the messages meant for the lead.
const NO_AGENT_VIEW: &str = "CLAUDE_CODE_DISABLE_AGENT_VIEW";

/// Why a lead could not take the goal up.
enum Failed {
    /// Its folder could not be given to it; said with what to do.
    Folder(share::Why),
    Start(ApiError),
}

impl Leads {
    /// `handover` is the change of leads under way, or the one this comes to: a lead whose usage
    /// is used up is left for the next account's where the person turned that on.
    pub(super) async fn take_up(
        &self,
        daemon: &Arc<Daemon>,
        slot: &Slot,
        handover: &mut Option<Handover>,
    ) -> TakeUp {
        let Some(goal) = self.core.goal(&slot.goal) else {
            return TakeUp::Over;
        };
        if goal.is_archived || daemon.shutdown.is_cancelled() {
            return TakeUp::Over;
        }
        if self.core.is_paused() {
            return self.wait_paused(slot, handover.as_ref()).await;
        }
        if self.guard.is_held(&goal.id) {
            // Only a program's end cut its turn short: the person's stop ends that too. Once a
            // lead was started for it, the line that one began with may be all that is left.
            let unfinished = handover.as_ref();
            if unfinished.is_none_or(|handover| handover.from.is_none()) {
                *handover = None;
                self.change_pending(&goal.id, Pending::stop_going_on).await;
            }
            return self.wait_stopped(slot, handover.as_ref()).await;
        }
        let cards = self.core.leads(&goal.project);
        // A folder the project no longer has is given to nobody.
        let folders = self.core.folders(&goal.project);
        let wanted = Wanted {
            goal: &goal,
            folders: &folders,
        };
        let mut next = self.next_accounts(&goal, &cards, handover.as_ref());
        let mut order = first_order(&goal, handover.as_ref());
        let mut refused: Option<(Lead, share::Why)> = None;
        for _ in 0..MAX_TRIES {
            let choice = self
                .choose(daemon, slot, &wanted, &cards, &order, &mut next)
                .await;
            self.keep_passed(&goal.id, handover, next.passed()).await;
            let lead = match choice {
                Choice::Take(lead) => lead,
                Choice::Leave(lead) => {
                    next.leave(&lead);
                    let left = self.leaving(daemon, &lead, handover.take());
                    order = first_order(&goal, Some(&left));
                    *handover = Some(left);
                    continue;
                }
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
                    return self
                        .wait_for_lead(slot, handover.as_ref(), Some(waiting))
                        .await;
                }
            };
            let handover = handover.as_ref();
            let short = self.waits_for_memory(daemon, slot, &lead, handover).await;
            if let Some(short) = short {
                return self.wait_for_memory(slot, handover, &lead, short).await;
            }
            let earlier;
            let mut wanted = wanted;
            match self.look_for_record(daemon, slot, &goal, &lead).await {
                Record::AsIs => {}
                Record::Back(session) => {
                    earlier = LeadGoal {
                        session: Some(session),
                        ..goal.clone()
                    };
                    wanted.goal = &earlier;
                }
                Record::Missing => {
                    self.change_pending(&goal.id, |pending| pending.anew = Some(Anew::Missing))
                        .await;
                }
                Record::Wait(awaited) => {
                    return self.wait_for_record(slot, handover, awaited).await;
                }
            }
            self.update(&goal.id, starting()).await;
            let failed = match self
                .launch(daemon, slot, &wanted, &cards, &lead, handover)
                .await
            {
                Ok(started) => return TakeUp::Started(Box::new(started)),
                Err(failed) => failed,
            };
            slot.set_running(None);
            let now = Timestamp::now();
            order = order.past(&lead);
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
        plan.ready_within = self.core.ready_within(lead.account).await;
        let session = plan.start.session().to_owned();
        // Hidden before it starts, so that no list ever shows it.
        self.owned
            .goal_session(daemon, &self.folder, &goal.id, &session)
            .await;
        let grant = self.core.grant(&goal.id, lead.account, &session);
        let code_mode = match lead.provider {
            Provider::Claude => self.code_mode(daemon, slot, lead.account, &session).await,
            Provider::Codex => CodeMode::of(None, false),
        };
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
        // Kept before anything goes in: the run may end before its program took it. What the
        // person said meanwhile stays behind it.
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
                lead: Some(lead.worker()),
                chat: Some(Some(live.chat())),
                host: Some(Some(live.host.id.clone())),
                menu_since: Some(None),
                delay: Some(handover.and_then(handover_delay)),
                goes_on_at: Some(None),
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
        let ready_within = plan.ready_within;
        let sent = self
            .send_first(daemon, goal, lead.provider, &live, plan)
            .await;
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
            is_resumed,
            ready_within,
            handover: handover.cloned(),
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
        let mode = account::mode(daemon, lead);
        let mut config = RunnerConfig::new(
            plan.start.clone(),
            LaunchChoice {
                provider: lead.provider,
                mode: Some(mode.mode),
                model: lead.model.clone(),
                effort: lead.effort.clone(),
                tier: None,
                worktree: None,
                engine: lead.engine,
                last_engine: None,
                plugin: None,
            },
        );
        config.title.clone_from(&goal.title);
        config.owned = Some(OwnedLaunch {
            server: OwnServer::Lead(grant.server.clone()),
            instructions: prompt::instructions(&prompt::About {
                provider: lead.provider,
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
                switched: &self.switched(goal),
            }),
            env: env(lead.provider, code_mode),
            person: PersonMessages::AtOnce,
            ready_within: plan.ready_within,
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
        let is_change = match &goal.lead {
            Some(previous) => *previous != lead.worker(),
            None => left.is_some_and(|left| left.worker() != lead.worker()),
        };
        let is_context_lost = plan.is_context_lost;
        if !is_change && !is_context_lost {
            return None;
        }
        let from = match (&goal.lead, left) {
            (Some(previous), Some(left)) if left.worker() == *previous => Some(left.named()),
            (Some(previous), _) => Some(lead_name(daemon, cards, previous).await),
            (None, left) => left.map(Left::named),
        };
        let left_for = handover.and_then(|handover| handover.cause);
        let anew_for = plan.anew.map(Anew::cause);
        // On the same lead, why its conversation was left; else why its lead was.
        let cause = if is_change {
            left_for.or(anew_for)
        } else {
            anew_for.or(left_for)
        };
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

/// What its program is started with besides its instructions.
fn env(provider: Provider, code_mode: CodeMode) -> Vec<(String, String)> {
    match provider {
        Provider::Claude => {
            let no_agent_view = (NO_AGENT_VIEW.to_owned(), "1".to_owned());
            code_mode.env().into_iter().chain([no_agent_view]).collect()
        }
        Provider::Codex => Vec::new(),
    }
}

/// The goal stays with the lead that ran it, unless it moves on from one (to the card a switch
/// planned ahead chose); one that never ran goes to the card the person asked for first.
fn first_order(goal: &LeadGoal, handover: Option<&Handover>) -> Order {
    if let Some(handover) = handover
        && let Some(from) = &handover.from
    {
        let from = from.worker();
        return match &handover.to {
            _ if handover.is_anew() => Order::From(from),
            Some(card) => Order::To(card.clone(), from),
            None => Order::After(from),
        };
    }
    match (&goal.lead, &goal.wanted) {
        (Some(lead), _) => Order::From(lead.clone()),
        (None, Some(card)) => Order::Card(card.clone()),
        (None, None) => Order::First,
    }
}

/// `worker` by its card's name for it, else by its account's.
pub(super) async fn lead_name(
    daemon: &Daemon,
    cards: &[CrewMember],
    worker: &TeamMemberRef,
) -> TeamMemberName {
    let mut leads = cards.iter().filter_map(Lead::of);
    if let Some(lead) = leads.find(|lead| lead.worker() == *worker) {
        return lead.named();
    }
    let name = match (worker.account(), worker.provider()) {
        (Some(account), Some(provider)) => crate::resolve::instance(daemon, &account.to_string())
            .await
            .map(|instance| instance.worker_name(provider))
            .unwrap_or_default(),
        _ => String::new(),
    };
    TeamMemberName {
        worker: worker.clone(),
        name,
    }
}
