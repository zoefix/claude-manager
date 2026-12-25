//! A switch planned ahead (`docs/crew.md`〈駕駛員對話〉): the conversation's record grew past the
//! size the person is warned at, or its lead's account used 90 % of a usage window while another
//! lead card can take over, whose seat no other goal's plan is bound for. The lead is asked once,
//! for a short handover note, and the goal moves once that is written or past a set time
//! (`Timing::note`), each only while nothing is under way: no turn, none of the person's words on
//! their way in, nothing merged or closed, the goal not landing nor handing in. What the person
//! said while the lead wrote its note goes along, and so does the note, also when the goal moves
//! before for anything else, such as a usage limit. With no other lead card the person is told
//! instead, once for each reset of the window. The plan is kept in memory only: after a restart
//! it is made again, and the note asked for again.

use std::sync::Arc;

use cm_chat_proto::{ChatEventBody, ItemBody};
use cm_proto::{
    CrewHandoverNote, CrewHandoverPlan, MAX_CREW_HANDOVER_NOTE_BYTES, TeamHandoverCause,
    TeamQuotaWindow,
};
use jiff::Timestamp;
use tokio::time::Instant;

use super::super::limits::nearly_full;
use super::super::pending::{Anew, Handover};
use super::super::pick::Lead;
use super::super::sending::{NEWS_KEY, Sending, Sent, key};
use super::super::{lock, notes, prompt};
use super::{Follow, Next, is_turn};
use crate::crew::jobs::without_secrets;
use crate::crew::lead_port::LeadUsage;

/// How often another lead card is looked for while none could take over.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub(super) struct Planned {
    why: Why,
    since: Timestamp,
    /// Past it the goal moves without a note, as the person is shown.
    due_at: Timestamp,
    step: Step,
    /// What the person said while the lead was asked for its note, which that turn puts off:
    /// it goes along to the lead that takes over.
    heard: Vec<String>,
}

enum Why {
    /// The record grew past the size the person is warned at: a new conversation on the same
    /// lead takes over.
    Large,
    /// Its lead's account has nearly used up `usage`'s window: `to` takes over.
    NearlyFull { usage: LeadUsage, to: Lead },
}

enum Step {
    /// Not asked yet: something is under way.
    Unasked,
    /// The ask is on its way in.
    Asked,
    /// The ask went in: what the lead says until its turn ends is the note, by item.
    Writing(Vec<(String, String)>),
    /// The lead's turn ended, with what it wrote if anything.
    Written(Option<String>),
}

impl Why {
    fn cause(&self) -> TeamHandoverCause {
        match self {
            Self::Large => TeamHandoverCause::RecordTooLarge,
            Self::NearlyFull { .. } => TeamHandoverCause::NearlyFull,
        }
    }

    /// Why the lead is about to hand over, as it is told.
    fn words(&self) -> String {
        match self {
            Self::Large => "The record of this conversation has grown large, so the goal goes on \
                            in a new conversation of yours shortly."
                .to_owned(),
            Self::NearlyFull { usage, to } => {
                let window = match usage.window {
                    TeamQuotaWindow::FiveHour => "5-hour",
                    TeamQuotaWindow::Weekly => "weekly",
                };
                format!(
                    "Your account has used {}% of its {window} usage, so the pilot card {} takes \
                     this goal over shortly.",
                    usage.percent,
                    to.name.replace(['\n', '\r'], " ")
                )
            }
        }
    }
}

impl Planned {
    /// Whether the goal moves as soon as it may.
    fn is_due(&self, now: Timestamp) -> bool {
        matches!(self.step, Step::Written(_)) || now >= self.due_at
    }

    /// The card it is bound for.
    fn to(&self) -> Option<&Lead> {
        match &self.why {
            Why::Large => None,
            Why::NearlyFull { to, .. } => Some(to),
        }
    }

    /// As the person sees it.
    fn shown(&self) -> CrewHandoverPlan {
        CrewHandoverPlan {
            cause: self.why.cause(),
            since: self.since,
            is_asked: !matches!(self.step, Step::Unasked),
            until: self.due_at,
            to: self.to().map(|to| to.name.clone()),
        }
    }

    /// What goes along when the goal moves, as planned or not: the person's words the ask put
    /// off, before those left unanswered since, and the note `by` wrote, once written.
    pub(super) fn pass_on(&self, handover: &mut Handover, by: &str) {
        let left = std::mem::take(&mut handover.unanswered);
        let heard = self.heard.iter().filter(|words| !left.contains(words));
        handover.unanswered = heard.cloned().chain(left.iter().cloned()).collect();
        handover.is_interrupted |= !self.heard.is_empty();
        if let Step::Written(Some(text)) = &self.step {
            handover.note = Some(CrewHandoverNote {
                text: text.clone(),
                by: by.to_owned(),
                at: Timestamp::now(),
                cause: self.why.cause(),
            });
        }
    }
}

/// What of the lead's words is kept as its note: its turn's replies, in order. It goes to
/// another account, so a line that looks like it holds a secret is left out.
fn note_of(said: &[(String, String)]) -> Option<String> {
    let words: Vec<&str> = said
        .iter()
        .map(|(_, text)| text.trim())
        .filter(|text| !text.is_empty())
        .collect();
    notes::cut(&without_secrets(&words.join("\n\n")))
}

/// When a note asked for at `since` is waited for until.
fn due(since: Timestamp, wait: std::time::Duration) -> Timestamp {
    jiff::SignedDuration::try_from(wait)
        .ok()
        .and_then(|wait| since.checked_add(wait).ok())
        .unwrap_or(since)
}

impl Follow<'_> {
    /// Plans a switch for `why`, unless one is planned already.
    fn plan(&mut self, why: Why) {
        if self.planned.is_some() {
            return;
        }
        let since = Timestamp::now();
        tracing::info!(goal = self.slot.goal, cause = ?why.cause(), "a goal's lead is to hand over ahead; it is asked for a note first");
        self.planned = Some(Planned {
            why,
            since,
            due_at: due(since, self.leads.timing().note),
            step: Step::Unasked,
            heard: Vec::new(),
        });
        self.show_plan();
    }

    /// The plan as the person sees it, and the card it is bound for, whose seat other goals'
    /// plans leave to it.
    fn show_plan(&self) {
        let planned = self.planned.as_ref();
        *lock(&self.slot.planned) = planned.map(Planned::shown);
        *lock(&self.slot.bound_for) = planned.and_then(Planned::to).map(|to| to.card.clone());
    }

    /// A plan that no longer holds is dropped.
    pub(super) fn drop_plan(&mut self) {
        if self.planned.take().is_some() {
            self.show_plan();
        }
    }

    /// The record was read at `bytes`: past the size the person is warned at, the goal is to go
    /// on in a new conversation.
    pub(super) fn plan_for_record(&mut self, bytes: u64) {
        if super::super::record::is_large(bytes) {
            self.plan(Why::Large);
        }
    }

    /// As runs are looked over: a switch to plan for the lead's usage, the note to ask for, and
    /// whether the goal moves now.
    pub(super) async fn plan_ahead(&mut self) -> Option<Next> {
        if !self.went_live {
            return None;
        }
        self.plan_for_usage().await;
        self.go_ahead().await
    }

    /// Plans a switch to another lead card when the lead's account has nearly used up a window,
    /// or tells the person that none can take over; a window that reset meanwhile ends the plan.
    async fn plan_for_usage(&mut self) {
        let lead = self.started.lead.clone();
        let leads = self.leads;
        let core = &leads.core;
        let Some(usage) = nearly_full(&core.usage(&lead.worker(), lead.engine)) else {
            self.looked_for_spare = None;
            // At its note it is let finish: what that turn puts off is its own to go on with then.
            if !self.is_at_note() {
                self.call_off();
            }
            return;
        };
        if self.planned.is_some() {
            return;
        }
        let now = Instant::now();
        if self
            .looked_for_spare
            .is_some_and(|at| now.saturating_duration_since(at) < LOOK_AGAIN)
        {
            return;
        }
        self.looked_for_spare = Some(now);
        match self.spare(None).await {
            Some(to) => self.plan(Why::NearlyFull { usage, to }),
            None => leads.tell_alone(&self.slot.goal, &lead.worker(), usage),
        }
    }

    /// Whether a switch for the lead's usage is off, as it has some again: it stays.
    fn call_off(&mut self) -> bool {
        let lead = &self.started.lead;
        let to = self.planned.as_ref().and_then(Planned::to);
        let usage = self.leads.core.usage(&lead.worker(), lead.engine);
        if to.is_none() || nearly_full(&usage).is_some() {
            return false;
        }
        tracing::info!(
            goal = self.slot.goal,
            "a goal's lead has usage again; it stays"
        );
        self.drop_plan();
        true
    }

    /// Another lead card than the lead's own that can take the goal over now, `first` before the
    /// others.
    async fn spare(&self, first: Option<&str>) -> Option<Lead> {
        let daemon = self.daemon()?;
        let from = self.started.lead.worker();
        self.leads.spare(&daemon, &self.slot, &from, first).await
    }

    /// A switch to another lead card still has one to go to, the one chosen if it can, as
    /// another goal may have taken its seat meanwhile; else the plan ends and the person is
    /// told. A new conversation of the lead's own always has.
    async fn still_has_spare(&mut self) -> bool {
        let Some(Planned {
            why: Why::NearlyFull { usage, to },
            ..
        }) = &self.planned
        else {
            return true;
        };
        let (usage, card) = (*usage, to.card.clone());
        match self.spare(Some(&card)).await {
            Some(spare) => {
                if let Some(Planned {
                    why: Why::NearlyFull { to, .. },
                    ..
                }) = &mut self.planned
                {
                    *to = spare;
                }
                self.show_plan();
                true
            }
            None => {
                tracing::info!(
                    goal = self.slot.goal,
                    "no other lead card can take a goal over any more; its lead stays"
                );
                self.drop_plan();
                let worker = self.started.lead.worker();
                self.leads.tell_alone(&self.slot.goal, &worker, usage);
                false
            }
        }
    }

    /// Asks for the note, or moves the goal once that is due: only while nothing is under way,
    /// so that the ask is alone in its turn and none of the person's words is left behind.
    pub(super) async fn go_ahead(&mut self) -> Option<Next> {
        let (is_due, is_unasked) = {
            let planned = self.planned.as_ref()?;
            let is_unasked = matches!(planned.step, Step::Unasked);
            (planned.is_due(Timestamp::now()), is_unasked)
        };
        let slot = Arc::clone(&self.slot);
        // Paused, or stopped by the person, it waits as everything else does.
        let is_held = self.leads.core.is_paused() || self.leads.guard.is_held(&slot.goal);
        if is_held || !self.is_quiet(is_unasked && !is_due).await {
            return None;
        }
        if is_due {
            if self.leads.core.is_merging(&slot.goal)
                || self.call_off()
                || !self.still_has_spare().await
            {
                return None;
            }
            // What the runner gave out until now first (`catch_up`): the person's words a turn
            // answered stay behind, and a turn begun meanwhile goes on. Boxed, as a turn's end
            // taken in there may come back here (`turn_over`).
            if let Some(next) = Box::pin(self.catch_up()).await {
                return Some(next);
            }
            if !self.is_quiet(false).await {
                return None;
            }
            let planned = self.planned.take()?;
            return Some(self.switch_ahead(planned).await);
        }
        if is_unasked && self.still_has_spare().await {
            self.ask_for_note().await;
        }
        None
    }

    /// No turn is on, and none of the person's words wait to go in, which would begin one; for
    /// the ask, nothing at all waits, a turn cut short to go on with included.
    async fn is_quiet(&self, is_for_ask: bool) -> bool {
        let state = self.started.live.runner.status().borrow().status.state;
        let is_waiting = !self.sent.is_empty() || self.again.at.is_some();
        if self.is_turn_on || is_turn(state) || is_for_ask && is_waiting {
            return false;
        }
        let Ok(waiting) = self.started.live.runner.waiting().await else {
            return false;
        };
        waiting
            .iter()
            .all(|message| !is_for_ask && message.key.starts_with(NEWS_KEY))
    }

    /// Whether news waits for the switch: the lead is writing its note, or is about to go.
    pub(super) fn is_handing_over(&self) -> bool {
        self.planned.as_ref().is_some_and(|planned| {
            !matches!(planned.step, Step::Unasked) || planned.is_due(Timestamp::now())
        })
    }

    async fn ask_for_note(&mut self) {
        let Some(daemon) = self.daemon() else {
            return;
        };
        let Some(planned) = &self.planned else {
            return;
        };
        let text = prompt::inert(&prompt::handover_ask(&planned.why.words()));
        let key = key(NEWS_KEY);
        let taken = daemon
            .chat
            .tell_as_daemon(&self.started.live, key.clone(), text.clone(), Vec::new())
            .await;
        if let Err(error) = taken {
            tracing::warn!(goal = self.slot.goal, code = %error.code, "a goal's conversation did not take the ask for a handover note; it is asked again");
            return;
        }
        tracing::info!(
            goal = self.slot.goal,
            "asked a goal's lead for a handover note"
        );
        if let Some(planned) = &mut self.planned {
            planned.step = Step::Asked;
        }
        self.show_plan();
        self.went_in(Sent::new(key, text, Sending::News(Vec::new())));
    }

    /// A row of the conversation went in: the ask, the lead's note follows.
    pub(super) fn saw_row(&mut self, text: &str) {
        let Some(planned) = &mut self.planned else {
            return;
        };
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if matches!(planned.step, Step::Asked) && words.contains(prompt::NOTE_ASKED) {
            planned.step = Step::Writing(Vec::new());
        }
    }

    /// The person said `words` in the conversation: while the lead is asked for its note, that
    /// turn puts them off, so they go along to the lead that takes over.
    pub(super) fn heard_meanwhile(&mut self, words: &str) {
        if let Some(planned) = &mut self.planned
            && matches!(planned.step, Step::Asked | Step::Writing(_))
            && !words.is_empty()
        {
            planned.heard.push(words.to_owned());
        }
    }

    /// The person waits for no answer to what the note put off.
    pub(super) fn forget_heard(&mut self) {
        if let Some(planned) = &mut self.planned {
            planned.heard.clear();
        }
    }

    /// Whether the lead was asked for its note, and that turn is not over.
    fn is_at_note(&self) -> bool {
        let step = self.planned.as_ref().map(|planned| &planned.step);
        matches!(step, Some(Step::Asked | Step::Writing(_)))
    }

    /// Whether the turn under way is the one the lead writes its note in.
    pub(super) fn is_writing_note(&self) -> bool {
        let step = self.planned.as_ref().map(|planned| &planned.step);
        matches!(step, Some(Step::Writing(_)))
    }

    /// The lead's words while it writes its note.
    pub(super) fn hear_note(&mut self, body: &ChatEventBody) {
        let Some(Planned {
            step: Step::Writing(said),
            ..
        }) = &mut self.planned
        else {
            return;
        };
        let room = |kept: &str| kept.len() < 2 * MAX_CREW_HANDOVER_NOTE_BYTES;
        match body {
            ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => {
                let ItemBody::Assistant { text, .. } = &item.body else {
                    return;
                };
                match said.iter_mut().find(|(id, _)| *id == item.id) {
                    Some((_, kept)) => kept.clone_from(text),
                    None => said.push((item.id.clone(), text.clone())),
                }
            }
            ChatEventBody::TextAppended { id, text } => {
                if let Some((_, kept)) = said.iter_mut().find(|(kept, _)| kept == id)
                    && room(kept)
                {
                    kept.push_str(text);
                }
            }
            _ => {}
        }
    }

    /// A turn ended: the one the lead wrote its note in, maybe. One that did not end well
    /// leaves no note.
    pub(super) fn note_turn_ended(&mut self, is_done: bool) {
        let Some(planned) = &mut self.planned else {
            return;
        };
        if let Step::Writing(said) = &planned.step {
            let note = if is_done { note_of(said) } else { None };
            planned.step = Step::Written(note);
        }
    }

    /// The goal moves as planned, with the lead's note when it wrote one, and what the person
    /// said meanwhile.
    async fn switch_ahead(&mut self, planned: Planned) -> Next {
        self.show_plan();
        let cause = planned.why.cause();
        let mut handover = self.handover(cause, false);
        planned.pass_on(&mut handover, &self.started.lead.name);
        tracing::info!(
            goal = self.slot.goal,
            ?cause,
            has_note = handover.note.is_some(),
            persons = handover.unanswered.len(),
            "a goal's lead hands over as planned"
        );
        match planned.why {
            Why::Large => {
                self.leads
                    .change_pending(&self.slot.goal, |pending| pending.anew = Some(Anew::Large))
                    .await;
            }
            Why::NearlyFull { to, .. } => handover.to = Some(to.card),
        }
        self.hand_over_as(handover).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(window: TeamQuotaWindow, percent: u8) -> LeadUsage {
        LeadUsage {
            window,
            percent,
            resets_at: None,
        }
    }

    #[test]
    fn only_a_window_at_ninety_percent_plans_a_switch() {
        assert_eq!(nearly_full(&[used(TeamQuotaWindow::FiveHour, 89)]), None);
        let both = [
            used(TeamQuotaWindow::FiveHour, 91),
            used(TeamQuotaWindow::Weekly, 96),
        ];
        assert_eq!(nearly_full(&both), Some(both[1]));
        assert_eq!(
            nearly_full(&[used(TeamQuotaWindow::Weekly, 90)]),
            Some(used(TeamQuotaWindow::Weekly, 90)),
            "a week at 90 % holds no start yet, but its lead moves ahead"
        );
    }

    #[test]
    fn the_note_is_what_the_lead_replied_in_order() {
        let said = vec![
            ("a1".to_owned(), " Doing the login form.\n".to_owned()),
            ("a2".to_owned(), "  ".to_owned()),
            ("a3".to_owned(), "Next: the tests.".to_owned()),
        ];
        assert_eq!(
            note_of(&said).as_deref(),
            Some("Doing the login form.\n\nNext: the tests.")
        );
        assert_eq!(note_of(&[]), None);
    }

    #[test]
    fn a_note_goes_to_another_account_without_what_looks_like_a_secret() {
        let key = format!("ghp_{}", "a1".repeat(18));
        let said = vec![(
            "a1".to_owned(),
            format!("Deploy with GITHUB_TOKEN={key} set.\nThe tests are next."),
        )];
        let note = note_of(&said).unwrap();
        assert!(!note.contains(&key), "{note}");
        assert!(note.ends_with("The tests are next."), "{note}");
    }

    #[test]
    fn a_note_goes_to_another_account_without_any_line_of_a_private_key() {
        let body = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7";
        let said = vec![(
            "a1".to_owned(),
            format!(
                "The deploy key:\n-----BEGIN OPENSSH PRIVATE KEY-----\n{body}\n{body}\n\
                 -----END OPENSSH PRIVATE KEY-----\nThe tests are next."
            ),
        )];
        let note = note_of(&said).unwrap();
        assert!(!note.contains(body), "{note}");
        assert!(
            note.starts_with("The deploy key:") && note.ends_with("The tests are next."),
            "{note}"
        );
    }

    #[test]
    fn the_note_is_waited_for_until_the_time_the_person_is_shown() {
        let since: Timestamp = "2026-12-07T08:00:00Z".parse().unwrap();
        let due_at = due(since, std::time::Duration::from_secs(10 * 60));
        assert_eq!(due_at, "2026-12-07T08:10:00Z".parse().unwrap());
        let planned = Planned {
            why: Why::Large,
            since,
            due_at,
            step: Step::Asked,
            heard: Vec::new(),
        };
        assert_eq!(planned.shown().until, due_at);
        assert!(!planned.is_due("2026-12-07T08:09:59Z".parse().unwrap()));
        assert!(planned.is_due(due_at));
        let written = Planned {
            step: Step::Written(None),
            ..planned
        };
        assert!(written.is_due(since), "written, it goes at once");
    }
}
