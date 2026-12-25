//! Whom of the other accounts a goal goes on with by itself once its lead's usage is used up, or
//! nearly: nobody's, unless the person turned that on for the project
//! ([`super::CrewForLead::switches_accounts`]). Then the next lead cards of the same provider's
//! agent in other accounts come before every other lead, by the ways a goal changes leads anyway
//! (`live::planned`, `live::leave`), always in a new conversation.
//!
//! A goal leaves each of them for its usage once at most, and goes on by itself with none it found
//! used up on its way: once they all are, it stops as without this ([`super::pick`]), and no usage
//! that comes back but its own lead's moves it on. The person opens the way again by holding or
//! removing a card.

use cm_model::Provider;
use cm_proto::{CrewMember, TeamHandoverCause, TeamMemberRef};
use jiff::Timestamp;

use super::limits::{self, is_limit};
use super::pending::{Handover, Left, Stood};
use super::pick::{Lead, Order};
use super::{Leads, account};
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;

/// The next accounts of one goal, as it is taken up.
pub(super) struct NextAccounts<'a> {
    goal: &'a LeadGoal,
    leads: Vec<Lead>,
    /// Of which agents the person turned it on.
    on: Vec<Provider>,
    /// The lead the goal leaves for its usage.
    left: Option<TeamMemberRef>,
    /// Those found used up since it left that one.
    passed: Vec<TeamMemberRef>,
}

/// Whether a lead is left because its usage is used up, or nearly.
fn is_of_usage(cause: TeamHandoverCause) -> bool {
    is_limit(cause) || cause == TeamHandoverCause::NearlyFull
}

impl<'a> NextAccounts<'a> {
    fn new(
        goal: &'a LeadGoal,
        cards: &[CrewMember],
        on: Vec<Provider>,
        left: Option<TeamMemberRef>,
        passed: Vec<TeamMemberRef>,
    ) -> Self {
        Self {
            goal,
            leads: cards.iter().filter_map(Lead::of).collect(),
            on,
            left,
            passed,
        }
    }

    /// Whether the goal goes on with `lead` as the next account's.
    pub(super) fn is_open(&self, lead: &Lead) -> bool {
        let left = self.left.as_ref();
        left.is_some_and(|left| self.follows(lead, left))
    }

    /// Whether the goal, which came to `lead` and found it used up, leaves it for the next
    /// account's.
    pub(super) fn leaves(&self, lead: &Lead) -> bool {
        let left = lead.worker();
        self.left.is_none() && self.leads.iter().any(|next| self.follows(next, &left))
    }

    pub(super) fn leave(&mut self, lead: &Lead) {
        self.left = Some(lead.worker());
    }

    /// `lead` is used up as well.
    pub(super) fn pass(&mut self, lead: &Lead) {
        self.passed.push(lead.worker());
    }

    pub(super) fn passed(&self) -> &[TeamMemberRef] {
        &self.passed
    }

    /// `leads`, which stand in `order`, in the order to try: the card a planned switch goes to,
    /// the next accounts', then the others.
    pub(super) fn first(&self, leads: &[Lead], order: &Order) -> Vec<Lead> {
        let mut leads = leads.to_vec();
        leads.sort_by_key(|lead| match order {
            Order::To(card, _) if lead.card == *card => 0,
            _ if self.is_open(lead) => 1,
            _ => 2,
        });
        leads
    }

    fn follows(&self, next: &Lead, left: &TeamMemberRef) -> bool {
        let worker = next.worker();
        self.on.contains(&next.provider)
            && left.provider() == Some(next.provider)
            && left.account() != Some(next.account)
            && !next.is_held
            && !self.passed.contains(&worker)
            && !self.was_left(&worker)
    }

    /// Whether the goal left `worker` for its usage before.
    fn was_left(&self, worker: &TeamMemberRef) -> bool {
        self.goal.lead_changes.iter().any(|change| {
            change.cause.is_some_and(is_of_usage)
                && change.to.worker != *worker
                && change
                    .from
                    .as_ref()
                    .is_some_and(|from| from.worker == *worker)
        })
    }
}

impl Leads {
    /// Whom `goal`, which goes on as `handover` says, may go on with. One left at its limit is
    /// left no longer once that is over.
    pub(super) fn next_accounts<'a>(
        &self,
        goal: &'a LeadGoal,
        cards: &[CrewMember],
        handover: Option<&Handover>,
    ) -> NextAccounts<'a> {
        let mut next = NextAccounts::new(goal, cards, self.switched(goal), None, Vec::new());
        let Some(handover) = handover else {
            return next;
        };
        let from = handover.from.as_ref().map(Left::worker);
        let is_left = match handover.cause {
            Some(TeamHandoverCause::NearlyFull) => true,
            Some(cause) if is_limit(cause) => next
                .leads
                .iter()
                .any(|lead| Some(lead.worker()) == from && self.is_at_limit(lead)),
            _ => false,
        };
        next.left = from.filter(|_| is_left);
        next.passed.clone_from(&handover.passed);
        next
    }

    /// Whom `goal` may go on with ahead of the limit of `from`, which runs it.
    pub(super) fn next_accounts_after<'a>(
        &self,
        goal: &'a LeadGoal,
        cards: &[CrewMember],
        from: &TeamMemberRef,
    ) -> NextAccounts<'a> {
        let left = Some(from.clone());
        NextAccounts::new(goal, cards, self.switched(goal), left, Vec::new())
    }

    /// Whose agents `goal` goes on with in another account by itself.
    pub(super) fn switched(&self, goal: &LeadGoal) -> Vec<Provider> {
        Provider::ALL
            .into_iter()
            .filter(|provider| self.core.switches_accounts(&goal.project, *provider))
            .collect()
    }

    fn is_at_limit(&self, lead: &Lead) -> bool {
        self.core.resting(&lead.worker(), lead.engine).is_some()
    }

    /// The goal goes on with none of `passed` by itself, after a restart of the daemon neither.
    pub(super) async fn keep_passed(
        &self,
        goal: &str,
        handover: &mut Option<Handover>,
        passed: &[TeamMemberRef],
    ) {
        let Some(handover) = handover.as_mut().filter(|known| known.passed != passed) else {
            return;
        };
        handover.passed = passed.to_vec();
        self.keep_stood(goal, Stood::Waiting, Some(handover.clone()))
            .await;
    }

    /// What the goal goes on with from `lead`, which it came to and found used up. A change of
    /// leads from another one that is under way stays what it is.
    pub(super) fn leaving(
        &self,
        daemon: &Daemon,
        lead: &Lead,
        before: Option<Handover>,
    ) -> Handover {
        let before = before.unwrap_or_default();
        if let Some(from) = &before.from
            && from.worker() != lead.worker()
        {
            return before;
        }
        let known = self
            .book
            .away(account::key(daemon, lead), Timestamp::now())
            .map(|away| away.cause)
            .filter(|cause| is_limit(*cause));
        let read = || limits::cause_of(&self.core.usage(&lead.worker(), lead.engine));
        Handover {
            from: Some(lead.left()),
            cause: Some(known.unwrap_or_else(read)),
            to: None,
            ..before
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;
    use cm_proto::{TeamLeadChange, TeamMemberName};

    use super::super::pick::tests::card;
    use super::*;

    /// Three accounts' Codex around a Claude, and the Claude of the first of them.
    struct Cards {
        cards: Vec<CrewMember>,
        first: InstanceId,
        second: InstanceId,
        third: InstanceId,
        claude: InstanceId,
    }

    impl Cards {
        fn new() -> Self {
            let [first, second, third, claude] = std::array::from_fn(|_| InstanceId::generate());
            let cards = vec![
                card("mfirst", "First", TeamMemberRef::Codex(first)),
                card("mclaud", "Claude", TeamMemberRef::Account(claude)),
                card("msecnd", "Second", TeamMemberRef::Codex(second)),
                card("mfirs2", "First's Claude", TeamMemberRef::Account(first)),
                card("mthird", "Third", TeamMemberRef::Codex(third)),
            ];
            Self {
                cards,
                first,
                second,
                third,
                claude,
            }
        }

        fn lead(&self, name: &str) -> Lead {
            let found = self.cards.iter().find(|card| card.name == name).unwrap();
            Lead::of(found).unwrap()
        }

        fn open(&self, next: &NextAccounts<'_>) -> Vec<String> {
            let leads = self.cards.iter().filter_map(Lead::of);
            leads
                .filter(|lead| next.is_open(lead))
                .map(|lead| lead.name)
                .collect()
        }
    }

    fn goal(changes: Vec<TeamLeadChange>) -> LeadGoal {
        LeadGoal {
            id: "oabc12".into(),
            project: "gabc12".into(),
            title: "Fix the login page".into(),
            folder: "/Users/me/app".into(),
            session: None,
            lead: None,
            wanted: None,
            is_archived: false,
            lead_changes: changes,
        }
    }

    fn change(from: InstanceId, to: InstanceId, cause: TeamHandoverCause) -> TeamLeadChange {
        let named = |account| TeamMemberName {
            worker: TeamMemberRef::Codex(account),
            name: "Codex".into(),
        };
        TeamLeadChange {
            from: Some(named(from)),
            to: named(to),
            cause: Some(cause),
            context_lost: true,
            at: Timestamp::UNIX_EPOCH,
        }
    }

    fn codex() -> Vec<Provider> {
        vec![Provider::Codex]
    }

    #[test]
    fn a_goal_goes_on_with_no_other_accounts_until_the_person_turns_that_on() {
        let cards = Cards::new();
        let goal = goal(Vec::new());
        for left in [
            TeamMemberRef::Codex(cards.first),
            TeamMemberRef::Account(cards.claude),
        ] {
            let next = NextAccounts::new(&goal, &cards.cards, Vec::new(), Some(left), Vec::new());
            assert!(cards.open(&next).is_empty());
        }
        let next = NextAccounts::new(&goal, &cards.cards, Vec::new(), None, Vec::new());
        for card in &cards.cards {
            assert!(!next.leaves(&Lead::of(card).unwrap()), "{}", card.name);
        }
    }

    #[test]
    fn turned_on_it_is_codexs_alone() {
        let cards = Cards::new();
        let goal = goal(Vec::new());
        let next = |left| NextAccounts::new(&goal, &cards.cards, codex(), left, Vec::new());
        let of_first = next(Some(TeamMemberRef::Codex(cards.first)));
        assert_eq!(cards.open(&of_first), ["Second", "Third"]);
        let claude = next(Some(TeamMemberRef::Account(cards.claude)));
        assert!(
            cards.open(&claude).is_empty(),
            "a Claude at its limit goes on with no Codex"
        );
        let nobody = next(None);
        assert!(cards.open(&nobody).is_empty(), "none is left for its usage");
        assert!(nobody.leaves(&cards.lead("First")));
        assert!(!nobody.leaves(&cards.lead("Claude")));
        assert!(
            !of_first.leaves(&cards.lead("Second")),
            "one at a time: the next is passed over for that"
        );
    }

    #[test]
    fn each_is_left_for_its_usage_once_and_none_used_up_is_gone_back_to() {
        let mut cards = Cards::new();
        let (first, second, third) = (cards.first, cards.second, cards.third);
        let left = |account| Some(TeamMemberRef::Codex(account));
        for cause in [
            TeamHandoverCause::NearlyFull,
            TeamHandoverCause::FiveHourLimit,
            TeamHandoverCause::WeeklyLimit,
            TeamHandoverCause::UsageLimit,
        ] {
            let goal = goal(vec![change(first, second, cause)]);
            let next = NextAccounts::new(&goal, &cards.cards, codex(), left(second), Vec::new());
            assert_eq!(cards.open(&next), ["Third"], "{cause:?}");
        }
        let done = goal(vec![
            change(first, second, TeamHandoverCause::NearlyFull),
            change(second, third, TeamHandoverCause::WeeklyLimit),
        ]);
        let next = NextAccounts::new(&done, &cards.cards, codex(), left(third), Vec::new());
        assert!(cards.open(&next).is_empty());
        let next = NextAccounts::new(&done, &cards.cards, codex(), None, Vec::new());
        assert!(
            !next.leaves(&cards.lead("Third")),
            "nobody is left to go to"
        );
        // Left for anything else, it was not used up.
        let held = goal(vec![
            change(first, second, TeamHandoverCause::MemberHeld),
            change(third, third, TeamHandoverCause::WeeklyLimit),
        ]);
        let next = NextAccounts::new(&held, &cards.cards, codex(), left(second), Vec::new());
        assert_eq!(cards.open(&next), ["First", "Third"]);

        let fresh = goal(Vec::new());
        let mut next = NextAccounts::new(&fresh, &cards.cards, codex(), left(first), Vec::new());
        next.pass(&cards.lead("Second"));
        assert_eq!(cards.open(&next), ["Third"]);
        assert_eq!(next.passed(), [TeamMemberRef::Codex(second)]);
        cards.cards[4].is_held = true;
        let passed = next.passed().to_vec();
        let next = NextAccounts::new(&fresh, &cards.cards, codex(), left(first), passed);
        assert!(cards.open(&next).is_empty(), "nor one that is held");
    }

    #[test]
    fn the_next_accounts_come_before_the_others() {
        let cards = Cards::new();
        let goal = goal(Vec::new());
        let from = TeamMemberRef::Codex(cards.first);
        let leads: Vec<Lead> = ["Claude", "Second", "First's Claude", "Third", "First"]
            .map(|name| cards.lead(name))
            .to_vec();
        let names = |next: &NextAccounts<'_>, order: &Order| -> Vec<String> {
            let tried = next.first(&leads, order).into_iter();
            tried.map(|lead| lead.name).collect()
        };
        let after = Order::After(from.clone());
        let on = NextAccounts::new(&goal, &cards.cards, codex(), Some(from.clone()), Vec::new());
        assert_eq!(
            names(&on, &after),
            ["Second", "Third", "Claude", "First's Claude", "First"]
        );
        let planned = Order::To("mclaud".into(), from.clone());
        assert_eq!(
            names(&on, &planned),
            ["Claude", "Second", "Third", "First's Claude", "First"]
        );
        let off = NextAccounts::new(&goal, &cards.cards, Vec::new(), Some(from), Vec::new());
        for order in [after, planned] {
            assert_eq!(
                names(&off, &order),
                ["Claude", "Second", "First's Claude", "Third", "First"],
                "as they stand"
            );
        }
    }
}
