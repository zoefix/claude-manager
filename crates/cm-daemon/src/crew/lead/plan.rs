//! How a lead's Claude Code comes to a goal's conversation, and what goes in first:
//!
//! - A goal that never ran starts a new conversation under an id the daemon made, with the
//!   person's first message.
//! - Otherwise the same session goes on (`--resume`) when the lead stays, or when both the
//!   lead before and this one sync their conversations (one library, `docs/conversation-sync.md`)
//!   and its record is in that library on this computer; a turn the change cut short goes on
//!   with `[Pilot handed over …] Continue where you left off.`
//! - Without that, the new lead starts a new conversation from a brief (`contextLost`): always
//!   when it goes to the agent of another provider, or to Codex in another account; so too
//!   when its record names another Claude sign-in than the one the new lead runs as, which
//!   Claude Code would ask about with nobody there to answer (`chat::session_owner`), unless the
//!   person agreed for their organization.
//! - So does a conversation the person has it leave, or whose record is too large for Claude
//!   Code to take up again (`record`): the brief holds what that one summarized last. So too one
//!   the person cleared with nothing said since, and one whose record is gone (`missing`).
//! - Every such brief holds the goal's handover page (`crew::news`), and the note the lead
//!   before wrote when a planned switch asked it for one (`live::planned`); after a switch
//!   nobody planned, the latest note kept, said to be an earlier one, and what the conversation
//!   it could not take along summarized last.
//!
//! The note of the conversion from the old 協作 goes along in the instructions until a turn read
//! it. Taking a goal up begins no turn by itself unless one was cut short: the person's words, or
//! news, do.

use std::time::Duration;

use cm_model::Provider;
use cm_proto::{CrewHandoverNote, TeamMemberRef};

use super::pending::{Anew, Handover, Pending, Queued};
use super::pick::Lead;
use super::{Leads, account, prompt, record};
use crate::chat::runners::LaunchStart;
use crate::crew::engine::READY;
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;

pub(super) struct Plan {
    pub(super) start: LaunchStart,
    /// The person's first message, while it waits.
    pub(super) first: Option<String>,
    /// What goes in after it.
    pub(super) pending: Pending,
    pub(super) is_context_lost: bool,
    /// The new conversation takes the place of one left for this.
    pub(super) anew: Option<Anew>,
    /// How many of the person's messages waited as it was made.
    pub(super) said: usize,
    /// The goal's open items, as its instructions tell them.
    pub(super) open: String,
    /// How long its Claude Code may take to get going.
    pub(super) ready_within: Duration,
}

impl Plan {
    fn new(start: LaunchStart, mut pending: Pending) -> Self {
        // A new conversation is what was asked for.
        if !start.is_resumed() {
            pending.anew = None;
        }
        Self {
            said: pending.queued.len(),
            start,
            first: None,
            pending,
            is_context_lost: false,
            anew: None,
            open: String::new(),
            ready_within: READY,
        }
    }
}

fn new_session() -> String {
    uuid::Uuid::new_v4().hyphenated().to_string()
}

/// The id `goal`'s conversation was given, where one that nothing went into starts again under it
/// with `lead`: Claude Code takes the id it is given. Codex names each new one itself, so that
/// there is none to give again.
fn given_id(goal: &LeadGoal, lead: &Lead) -> Option<String> {
    let before = goal.lead.as_ref().and_then(TeamMemberRef::provider);
    match (before, lead.provider) {
        (None | Some(Provider::Claude), Provider::Claude) => goal.session.clone(),
        (Some(Provider::Codex), _) | (_, Provider::Codex) => None,
    }
}

impl Leads {
    pub(super) async fn plan(
        &self,
        daemon: &Daemon,
        goal: &LeadGoal,
        lead: &Lead,
        handover: Option<&Handover>,
    ) -> Plan {
        // Kept at once: the core tells it only here.
        if let Some(note) = self.core.take_conversion_note(&goal.id) {
            let note = prompt::inert(&note);
            self.change_pending(&goal.id, move |pending| pending.note = Some(note))
                .await;
        }
        let (first, mut pending) = self.kept(&goal.id).await;
        let said = pending.queued.len();
        if let Some(text) = first {
            // Its first message never went in: it starts as new, under the id it was given if
            // it has one, which the bridge finds and takes up should Claude Code have written it;
            // under another when a new conversation is wanted.
            let given = given_id(goal, lead).filter(|_| pending.anew.is_none());
            let session = given.unwrap_or_else(new_session);
            return Plan {
                first: Some(text),
                ..Plan::new(LaunchStart::New { session }, pending)
            };
        }
        let Some(session) = goal.session.clone() else {
            let session = new_session();
            return Plan::new(LaunchStart::New { session }, pending);
        };
        let from = handover.and_then(|handover| handover.from.as_ref());
        let cause = handover.and_then(|handover| handover.cause);
        let note = handover.and_then(|handover| handover.note.as_ref());
        let brief = |page: &str, summary: Option<&str>, earlier: Option<&CrewHandoverNote>| {
            let from = from.filter(|from| from.worker() != lead.worker());
            let given = prompt::Given {
                page,
                note: note.or(earlier),
                is_earlier_note: note.is_none() && earlier.is_some(),
            };
            prompt::brief(&goal.title, from, cause, summary, given)
        };
        if pending.is_fresh && pending.line.is_some() {
            // The brief a new conversation was to start from never went in, so nothing of it was
            // written: it starts again under the same id, as things stand now. One with what a
            // conversation left summarized, or what its lead wrote, stays as it is.
            let line = pending.line.as_deref();
            let is_kept = line.is_some_and(|line| {
                prompt::is_anew_brief(line) || has_note(line) || prompt::holds_summary(line)
            });
            if !is_kept {
                let is_quiet = pending.is_quiet;
                let page = self.core.handover_page(&goal.id).await;
                let earlier = self.earlier_note(&goal.id, handover).await;
                pending.begin_with(brief(&page, None, earlier.as_ref()), true, is_quiet);
            }
            let given = given_id(goal, lead).filter(|_| pending.anew.is_none());
            let session = given.unwrap_or_else(new_session);
            return Plan::new(LaunchStart::New { session }, pending);
        }
        let mut anew = pending.anew;
        let ran = goal.lead.as_ref();
        if anew.is_none() && account::can_take_up(daemon, &session, ran, lead).await {
            let bytes = self.record_bytes(daemon, &goal.id, lead, &session).await;
            if bytes.is_some_and(record::is_too_large) {
                tracing::info!(goal = goal.id, instance = %lead.account, ?bytes, "a goal's conversation is too large to take up again; it goes on in a new one");
                anew = Some(Anew::TooLarge);
            } else if account::crossing(daemon, &session, goal, lead)
                .await
                .is_anew()
            {
                tracing::info!(goal = goal.id, instance = %lead.account, "a goal's conversation is another Claude sign-in's, which Claude Code would ask about; it starts over from a brief");
            } else {
                // What a lead that never got going was to begin with waits still.
                let is_told = from.is_none() && pending.line.is_some();
                if handover.is_some_and(|handover| handover.is_interrupted) && !is_told {
                    let line = match from {
                        Some(from) if from.worker() == lead.worker() => {
                            prompt::taken_up_again(&lead.name, lead.provider, cause)
                        }
                        Some(from) => {
                            prompt::handed_over(&from.card, from.provider, &lead.name, cause)
                        }
                        None if ran == Some(&lead.worker()) => prompt::cut_short(&lead.name),
                        None => {
                            let from = "the pilot before";
                            prompt::handed_over(from, lead.provider, &lead.name, cause)
                        }
                    };
                    pending.begin_with(line, false, false);
                }
                return Plan::new(LaunchStart::Resume { session }, pending);
            }
        }
        let is_missing = anew == Some(Anew::Missing);
        // The line of the change that cut a turn short waits still when its conversation never
        // got going.
        let is_cut_short = handover.is_some_and(|handover| handover.is_interrupted)
            || (is_missing && pending.line.is_some() && !pending.is_quiet);
        let page = self.core.handover_page(&goal.id).await;
        if let Some(why) = anew {
            // Nothing is left of the conversation: an earlier note says more than none.
            let earlier = if is_missing && note.is_none() {
                self.latest_note(&goal.id).await
            } else {
                None
            };
            let given = prompt::Given {
                page: &page,
                note: note.or(earlier.as_ref()),
                is_earlier_note: earlier.is_some(),
            };
            let line = self
                .anew_brief(daemon, goal, &session, lead, why, given)
                .await;
            // Asked for, the lead says where the goal stands; else the brief goes along with
            // what comes.
            let is_quiet = why != Anew::Asked && !is_cut_short;
            pending.begin_with(line, true, is_quiet);
        } else {
            tracing::info!(goal = goal.id, instance = %lead.account, "a goal's conversation can't come along to its new lead; it starts over from a brief");
            let summary = record::last_summary(daemon, goal, &session, lead).await;
            let earlier = self.earlier_note(&goal.id, handover).await;
            let line = brief(&page, summary.as_deref(), earlier.as_ref());
            pending.begin_with(line, true, !is_cut_short);
        }
        if let Some(handover) = handover {
            let unanswered = handover.unanswered.iter().cloned();
            pending.carry_first(unanswered.map(Queued::told_again));
        }
        Plan {
            is_context_lost: true,
            anew,
            said,
            ..Plan::new(
                LaunchStart::New {
                    session: new_session(),
                },
                pending,
            )
        }
    }
}

/// Whether the brief `line` holds what the lead before wrote, which a later brief would lose.
fn has_note(line: &str) -> bool {
    prompt::holds_given(line) && line.contains(prompt::NOTE_OPENS)
}

impl Leads {
    /// For a switch nobody planned, which has no note of its own, the latest one kept.
    async fn earlier_note(
        &self,
        goal: &str,
        handover: Option<&Handover>,
    ) -> Option<CrewHandoverNote> {
        if !handover.is_some_and(|handover| handover.note.is_none()) {
            return None;
        }
        self.latest_note(goal).await
    }

    async fn latest_note(&self, goal: &str) -> Option<CrewHandoverNote> {
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        tokio::task::spawn_blocking(move || super::notes::read(&folder, &goal).into_iter().next())
            .await
            .ok()
            .flatten()
    }
}
