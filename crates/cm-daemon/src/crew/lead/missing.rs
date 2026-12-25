//! Whether the record of a goal's conversation is there, before a lead takes it up again
//! (`chat::sight`). Claude Code does not go on with a conversation it finds no record of: it says
//! so and ends, however often it is started. That is the conversation's own trouble, never its
//! lead's account's, on which other goals run.
//!
//! - Gone for certain, a new conversation on the same lead goes on with the goal, once: when that
//!   one cannot get going either, the goal waits as after any other failed start.
//! - One nothing was ever said in, which Claude Code itself moved on to (its list of sessions),
//!   takes nobody's place: the one it moved on from, which has a record, goes on.
//! - While the account's conversations are not all in place nothing is certain: its Linux has not
//!   mounted them yet and may have an old copy, or still moves its own to this computer. The goal
//!   waits until they are, and never starts anew by itself.
//! - Another lead reads what this computer has, where the last part may be missing while the Linux
//!   of the account that ran the goal last still has it: that one still moves it, starts, or has
//!   this computer's not mounted and a longer record of its own. The goal waits for it, also once
//!   that account stopped or failed, which the person opening the goal starts again.
//! - Where this computer cannot tell, the conversation is taken up as ever and Claude Code's own
//!   words decide.
//!
//! A conversation with Codex is its account's alone, and only that Codex tells whether it is
//! there: it is taken up as ever, and once that found none, a new one goes on.

use cm_model::{InstanceId, Provider};
use cm_proto::{
    CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting, TeamMemberName, TeamMemberRef,
};

use super::account::Standing;
use super::pending::Handover;
use super::pick::Lead;
use super::start::{TakeUp, lead_name};
use super::{Leads, Slot, account, lock};
use crate::chat::{self, KeptRecord, Records, Sight, record_size};
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;

/// How often in a row Claude Code may not find a record that is there: it may have come into
/// place just then.
const TRIES: u32 = 2;
/// How many of a goal's conversations are looked through for the last one with a record.
const LOOK_BACK: usize = 16;

/// What a goal's take-ups met of its conversation's record.
#[derive(Debug, Default)]
pub(super) struct Met {
    /// The conversation Claude Code said it finds no record of, and how often in a row.
    not_found: Option<(String, u32)>,
    /// The earlier conversation the goal went back to, once.
    back_to: Option<String>,
    waits: Option<Awaited>,
    /// The account whose Linux was last seen to have more of the conversation than this computer.
    has_more: Option<InstanceId>,
    /// The person has it tried again, and nothing was done about it yet.
    is_asked: bool,
}

/// The account whose record the goal waits for, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Awaited {
    account: InstanceId,
    name: String,
    why: CrewGoalWaitWhy,
}

impl Awaited {
    /// The same wait once its account stopped: nothing comes into place by itself any more.
    fn of_stopped(self) -> Self {
        let why = match self.why {
            CrewGoalWaitWhy::RecordNotFound => CrewGoalWaitWhy::RecordNotFound,
            _ => CrewGoalWaitWhy::RecordsAccountStopped,
        };
        Self { why, ..self }
    }
}

impl Slot {
    /// The lead's program found no record of `session`.
    pub(super) fn found_no_record(&self, session: &str) {
        let mut met = lock(&self.record);
        met.not_found = match met.not_found.take() {
            Some((known, times)) if known == session => Some((known, times.saturating_add(1))),
            _ => Some((session.to_owned(), 1)),
        };
    }

    /// Its conversation got going: what was met is over.
    pub(super) fn forget_record(&self) {
        *lock(&self.record) = Met::default();
    }

    /// The person has it tried again. Whose Linux has more of it stays known.
    pub(super) fn ask_for_record(&self) {
        let mut met = lock(&self.record);
        let has_more = met.has_more;
        *met = Met {
            has_more,
            is_asked: true,
            ..Met::default()
        };
    }

    /// Whether `last`'s Linux was last seen to have more of the conversation than this computer.
    fn has_more(&self, last: InstanceId) -> bool {
        lock(&self.record).has_more == Some(last)
    }

    /// As [`Self::has_more`], now that it was seen.
    fn note_more(&self, last: InstanceId, has_more: bool) {
        let mut met = lock(&self.record);
        if has_more {
            met.has_more = Some(last);
        } else if met.has_more == Some(last) {
            met.has_more = None;
        }
    }

    fn refusals(&self, session: &str) -> u32 {
        lock(&self.record)
            .not_found
            .as_ref()
            .filter(|(known, _)| known == session)
            .map_or(0, |(_, times)| *times)
    }
}

/// What a take-up does about the record of the goal's conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Record {
    /// The conversation goes on, or comes along or not, as ever.
    AsIs,
    /// This one, which the goal ran before, goes on in its place.
    Back(String),
    /// A new one goes on.
    Missing,
    /// The goal waits for it.
    Wait(Awaited),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Takes,
    Leaves,
    Waits(CrewGoalWaitWhy),
}

/// For the lead that ran the conversation last, whose Claude Code said `refusals` times in a row
/// that it finds no record.
fn verdict(sight: Sight, refusals: u32) -> Verdict {
    match sight {
        Sight::Gone => Verdict::Leaves,
        Sight::There if refusals < TRIES => Verdict::Takes,
        Sight::There => Verdict::Waits(CrewGoalWaitWhy::RecordNotFound),
        Sight::NotYet => Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted),
        Sight::InLinux | Sight::Unknown | Sight::Unmoved if refusals == 0 => Verdict::Takes,
        // Nothing moves it by itself any more: more waiting would change nothing.
        Sight::Unmoved => Verdict::Waits(CrewGoalWaitWhy::RecordNotFound),
        // Its Claude Code looked through all the account has.
        Sight::InLinux => Verdict::Leaves,
        Sight::Unknown => Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted),
    }
}

/// For another lead, which takes the conversation along only from the one library: where it
/// cannot, a new one starts from a brief as ever (`plan`).
fn verdict_elsewhere(sight: Sight) -> Verdict {
    match sight {
        Sight::Gone => Verdict::Leaves,
        Sight::NotYet => Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted),
        Sight::There | Sight::InLinux | Sight::Unknown | Sight::Unmoved => Verdict::Takes,
    }
}

/// What the account that ran the conversation last keeps from the next lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rest {
    /// Nothing: what this computer has is all there is, as far as can be known.
    Nothing,
    /// Its Linux moves it here, or may once it can.
    ToCome,
    /// Its Linux has more, and does not run.
    Away,
}

/// `is_more`: its Linux was last seen to have more of the conversation than this computer.
fn rest(standing: Option<Standing>, is_more: bool) -> Rest {
    match standing {
        // Whether it has any is seen once it is up.
        Some(Standing::Up(Records::Moving) | Standing::Starting) => Rest::ToCome,
        Some(Standing::Up(Records::Apart | Records::Unsaid)) if is_more => Rest::ToCome,
        Some(Standing::Stopped | Standing::Failed) if is_more => Rest::Away,
        _ => Rest::Nothing,
    }
}

/// Whether the Linux of an account that stands so has more of the conversation than this computer:
/// as `known` before, where it does not say.
fn says_more(standing: Option<Standing>, known: bool) -> bool {
    match standing {
        Some(Standing::Up(Records::Moving)) => true,
        Some(Standing::Up(Records::Joined | Records::Joining | Records::Own)) => false,
        _ => known,
    }
}

/// Whether a Linux that holds `there` bytes of a conversation has more of it than this computer,
/// which holds `here`; neither is known when it is none.
fn is_longer(here: Option<u64>, there: Option<u64>) -> bool {
    there.is_none_or(|there| there > here.unwrap_or(0))
}

impl Leads {
    /// What becomes of `goal`'s conversation as `lead` is about to take it up.
    pub(super) async fn look_for_record(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        goal: &LeadGoal,
        lead: &Lead,
    ) -> Record {
        let Some(session) = goal.session.as_deref() else {
            return Record::AsIs;
        };
        // One that starts as new, also when it was tried before, needs none.
        let (first, pending) = self.kept(&goal.id).await;
        let is_new = pending.is_fresh && pending.line.is_some();
        if first.is_some() || pending.anew.is_some() || is_new {
            return Record::AsIs;
        }
        let (waited, is_asked) = {
            let mut met = lock(&slot.record);
            (met.waits.take(), std::mem::take(&mut met.is_asked))
        };
        // Stopped meanwhile, it is not started for this: the goal goes on once it runs again, or
        // the person opens it.
        let waits_on = || {
            let waited = waited
                .as_ref()
                .filter(|waited| waited.account == lead.account && !is_asked)?;
            let is_stopped = account::standing(daemon, lead.account) == Some(Standing::Stopped);
            is_stopped.then(|| Record::Wait(waited.clone().of_stopped()))
        };
        if let Some(wait) = waits_on() {
            return wait;
        }
        let before = goal.lead.as_ref();
        let is_same = before == Some(&lead.worker());
        let last = match (lead.provider, before) {
            (Provider::Codex, _) => {
                let is_gone = is_same && slot.refusals(session) > 0;
                return if is_gone {
                    Record::Missing
                } else {
                    Record::AsIs
                };
            }
            (Provider::Claude, None) => None,
            (Provider::Claude, Some(TeamMemberRef::Account(last))) => Some(*last),
            // Another agent's stays with it.
            (Provider::Claude, Some(_)) => return Record::AsIs,
        };
        if !is_same {
            if !account::are_synced(daemon, last, lead.account).await {
                return Record::AsIs;
            }
            if let Some(last) = last
                && let Some(why) = self
                    .waits_for_last(daemon, slot, last, session, is_asked)
                    .await
            {
                let cards = self.core.leads(&goal.project);
                let worker = TeamMemberRef::Account(last);
                return Record::Wait(Awaited {
                    account: last,
                    name: lead_name(daemon, &cards, &worker).await.name,
                    why,
                });
            }
        }
        let sight = chat::sight(daemon, lead.account, session).await;
        let refusals = slot.refusals(session);
        let verdict = if is_same {
            verdict(sight, refusals)
        } else {
            verdict_elsewhere(sight)
        };
        if is_same {
            // What another lead waits for, should this one not run any more by then.
            let is_to_come = verdict == Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted);
            let known = is_to_come || slot.has_more(lead.account);
            let standing = account::standing(daemon, lead.account);
            slot.note_more(lead.account, says_more(standing, known));
        }
        // It may have begun to stop while the rest was looked at. Of one that does not run, a
        // record on this computer looks as if it were in place.
        if let Some(wait) = waits_on() {
            return wait;
        }
        match verdict {
            Verdict::Takes => Record::AsIs,
            Verdict::Waits(why) => Record::Wait(Awaited {
                account: lead.account,
                name: lead.worker_name.clone(),
                why,
            }),
            Verdict::Leaves => {
                let before = self.way_back(daemon, slot, lead, session).await;
                tracing::warn!(goal = goal.id, instance = %lead.account, ?sight, refusals, goes_back = before.is_some(), "the record of a goal's conversation is gone");
                match before {
                    Some(before) => Record::Back(before),
                    None if is_same => Record::Missing,
                    None => Record::AsIs,
                }
            }
        }
    }

    /// Why the goal waits for `last`, the account that ran it, before another lead takes it up:
    /// its Linux may have a part of `session` that this computer does not.
    async fn waits_for_last(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        last: InstanceId,
        session: &str,
        is_asked: bool,
    ) -> Option<CrewGoalWaitWhy> {
        let mut standing = account::standing(daemon, last);
        let mut is_more = slot.has_more(last);
        if standing == Some(Standing::Up(Records::Apart)) {
            let kept = KeptRecord::of(daemon, last, session.to_owned());
            let (here, there) =
                tokio::join!(kept.size(), record_size::in_linux(daemon, last, session));
            is_more = is_longer(here.ok().flatten(), there);
            // Asking took a while.
            standing = account::standing(daemon, last);
        }
        let is_more = says_more(standing, is_more);
        slot.note_more(last, is_more);
        let is_to_come = match rest(standing, is_more) {
            Rest::Nothing => return None,
            Rest::ToCome => true,
            Rest::Away => is_asked && start(daemon, last).await,
        };
        Some(if is_to_come {
            CrewGoalWaitWhy::RecordsNotMounted
        } else {
            CrewGoalWaitWhy::RecordsAccountStopped
        })
    }

    /// The conversation to go on with in place of `session`: gone back to once, so that two that
    /// Claude Code finds neither of never take turns.
    async fn way_back(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        lead: &Lead,
        session: &str,
    ) -> Option<String> {
        let known = lock(&slot.record).back_to.clone();
        if let Some(known) = known {
            // Else its lead could not start it: it was not tried yet.
            return (known != session).then_some(known);
        }
        let before = self
            .moved_on_from(daemon, &slot.goal, lead, session)
            .await?;
        lock(&slot.record).back_to = Some(before.clone());
        Some(before)
    }

    /// The conversation Claude Code moved on from by itself to `session`, which nothing was said
    /// in: the last one of `goal`'s before it with a record, when that ends with Claude Code going
    /// on elsewhere. One the person cleared or left ends otherwise, and stays left.
    async fn moved_on_from(
        &self,
        daemon: &Daemon,
        goal: &str,
        lead: &Lead,
        session: &str,
    ) -> Option<String> {
        for before in self.owned.before(goal, session).into_iter().take(LOOK_BACK) {
            if let Some(is_left) = record_size::is_moved_on(daemon, lead.account, &before).await {
                return is_left.then_some(before);
            }
        }
        None
    }

    /// The goal waits for the record of its conversation; looked for again whenever an account
    /// changes, and from time to time.
    pub(super) async fn wait_for_record(
        &self,
        slot: &Slot,
        handover: Option<&Handover>,
        awaited: Awaited,
    ) -> TakeUp {
        let Awaited { account, name, why } = awaited.clone();
        lock(&slot.record).waits = Some(awaited);
        let detail = match why {
            CrewGoalWaitWhy::RecordNotFound => format!(
                "{name}'s Claude Code does not find the record of the goal's conversation, which \
                 is there; try again, or go on in a new conversation"
            ),
            CrewGoalWaitWhy::RecordsAccountStopped => format!(
                "{name} does not run, and the goal's conversation can be gone on with in full only \
                 while its Linux does; opening the goal starts it, and the goal then goes on by \
                 itself"
            ),
            _ => format!(
                "{name}'s conversations are not all in place yet; the goal goes on by itself once \
                 they are"
            ),
        };
        let waiting = CrewGoalWaiting {
            reason: CrewGoalWaitReason::ClaudeNotReady,
            worker: Some(TeamMemberName {
                worker: TeamMemberRef::Account(account),
                name,
            }),
            until: None,
            detail: Some(detail),
            why: Some(why),
            short: None,
            wider: None,
        };
        self.wait_for_lead(slot, handover, Some(waiting)).await
    }
}

/// Starts `account`, which the person asked for: whether it starts now.
async fn start(daemon: &Daemon, account: InstanceId) -> bool {
    let Some(handle) = daemon.instances.get(account) else {
        return false;
    };
    let started = async {
        let instance = crate::resolve::instance(daemon, &account.to_string()).await?;
        daemon.auth.permit(&instance)?;
        handle.start(false).await
    };
    match started.await {
        Ok(_) => true,
        Err(error) => {
            tracing::warn!(instance = %account, code = %error.code, "an account could not start to move the rest of a goal's conversation");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOT_MOUNTED: Verdict = Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted);

    #[test]
    fn only_a_record_gone_for_certain_is_left() {
        for (sight, verdicts) in [
            (Sight::Gone, [Verdict::Leaves; 3]),
            (
                Sight::There,
                [
                    Verdict::Takes,
                    Verdict::Takes,
                    Verdict::Waits(CrewGoalWaitWhy::RecordNotFound),
                ],
            ),
            // Only in its Linux: Claude Code's own words are all there is.
            (
                Sight::InLinux,
                [Verdict::Takes, Verdict::Leaves, Verdict::Leaves],
            ),
            (Sight::NotYet, [NOT_MOUNTED; 3]),
            (Sight::Unknown, [Verdict::Takes, NOT_MOUNTED, NOT_MOUNTED]),
            // The move is over: it never comes to this computer by itself.
            (
                Sight::Unmoved,
                [
                    Verdict::Takes,
                    Verdict::Waits(CrewGoalWaitWhy::RecordNotFound),
                    Verdict::Waits(CrewGoalWaitWhy::RecordNotFound),
                ],
            ),
        ] {
            for (refusals, expected) in (0..).zip(verdicts) {
                assert_eq!(verdict(sight, refusals), expected, "{sight:?} {refusals}");
            }
        }
    }

    #[test]
    fn another_lead_waits_for_what_is_not_there_yet() {
        assert_eq!(verdict_elsewhere(Sight::NotYet), NOT_MOUNTED);
        assert_eq!(verdict_elsewhere(Sight::Gone), Verdict::Leaves);
        for sight in [Sight::There, Sight::InLinux, Sight::Unknown, Sight::Unmoved] {
            assert_eq!(verdict_elsewhere(sight), Verdict::Takes, "{sight:?}");
        }
    }

    #[test]
    fn another_lead_waits_for_what_the_last_account_may_still_have() {
        use Records::{Apart, Joined, Joining, Moving, Own, Unsaid};
        let up = |records| Some(Standing::Up(records));
        for (standing, unseen, seen_to_have_more) in [
            (up(Moving), Rest::ToCome, Rest::ToCome),
            (Some(Standing::Starting), Rest::ToCome, Rest::ToCome),
            (up(Apart), Rest::Nothing, Rest::ToCome),
            (up(Unsaid), Rest::Nothing, Rest::ToCome),
            (Some(Standing::Stopped), Rest::Nothing, Rest::Away),
            (Some(Standing::Failed), Rest::Nothing, Rest::Away),
            (up(Joined), Rest::Nothing, Rest::Nothing),
            (up(Joining), Rest::Nothing, Rest::Nothing),
            (up(Own), Rest::Nothing, Rest::Nothing),
            (None, Rest::Nothing, Rest::Nothing),
        ] {
            assert_eq!(rest(standing, false), unseen, "{standing:?}");
            assert_eq!(rest(standing, true), seen_to_have_more, "{standing:?}");
        }
    }

    #[test]
    fn a_linux_that_does_not_say_may_have_more() {
        assert!(is_longer(Some(300), Some(900)));
        assert!(is_longer(None, Some(1)));
        assert!(is_longer(Some(300), None));
        assert!(!is_longer(Some(900), Some(900)), "the same");
        assert!(!is_longer(Some(900), Some(300)), "an old copy");
        assert!(!is_longer(Some(900), Some(0)));
        assert!(!is_longer(None, Some(0)), "neither has any");
    }

    #[test]
    fn what_an_account_was_seen_to_have_stays_known_until_it_says_otherwise() {
        use Records::{Apart, Joined, Joining, Moving, Own, Unsaid};
        let up = |records| Some(Standing::Up(records));
        for known in [false, true] {
            assert!(says_more(up(Moving), known));
            for records in [Joined, Joining, Own] {
                assert!(!says_more(up(records), known), "{records:?}");
            }
            for standing in [
                up(Apart),
                up(Unsaid),
                Some(Standing::Starting),
                Some(Standing::Stopped),
                Some(Standing::Failed),
                None,
            ] {
                assert_eq!(says_more(standing, known), known, "{standing:?}");
            }
        }
    }
}
