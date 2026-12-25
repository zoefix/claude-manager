//! Who runs a goal's conversation: the lead that ran it last, else the lead card the person
//! asked for, else the first of the project's lead cards, in their order, that can take it now;
//! after a change of leads, the next one after the one that could not go on (wrapping round).
//! Only an account's own agents lead: a conversation of theirs is one the person can talk in. A
//! card cannot take it while the person holds it, or its account is gone, signed out, passed over
//! after a limit, at its limit as the usage readings say, or cannot be given the goal's folder
//! (one that does not have it yet is given it as it takes the goal), or while the card runs as
//! many goals as its seats. The card chosen is the goal's at once ([`super::Leads::claim`]): two
//! goals starting together never both take one card's last seat.
//!
//! A goal goes on with another account's Claude by itself, and with no other agent
//! ([`moves_by_itself_to`]): to that one only the person puts it ([`may_go_to`]), or what they
//! turned on for a lead whose usage is used up ([`super::next_account`]).

use cm_model::{InstanceId, Provider};
use cm_proto::{
    ClaudeEngine, CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting, CrewMember, CrewProblem,
    CrewWiderFolder, TeamHandoverCause, TeamMemberName, TeamMemberRef,
};
use jiff::Timestamp;

use super::limits::nearly_full;
use super::next_account::NextAccounts;
use super::pending::Left;
use super::{Leads, Slot, account, share};
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;

/// A lead card of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Lead {
    pub(super) card: String,
    /// The card's name, which the conversation calls it by.
    pub(super) name: String,
    pub(super) account: InstanceId,
    /// Whose agent there it is.
    pub(super) provider: Provider,
    /// What the crew calls it.
    pub(super) worker_name: String,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    /// Whose sign-in a Claude works with; `None` follows the account's setting.
    pub(super) engine: Option<ClaudeEngine>,
    /// Goals at once.
    pub(super) seats: usize,
    pub(super) is_held: bool,
    /// By the person, not by a plugin.
    pub(super) is_held_by_person: bool,
}

impl Lead {
    pub(super) fn of(card: &CrewMember) -> Option<Self> {
        Some(Self {
            card: card.id.clone(),
            name: card.name.clone(),
            account: card.worker.account()?,
            provider: card.worker.provider()?,
            worker_name: card.worker_name.clone(),
            model: card.model.clone(),
            effort: card.effort.clone(),
            engine: card.engine,
            seats: card.seats as usize,
            is_held: card.is_held,
            is_held_by_person: card.is_held && card.held_by.is_none(),
        })
    }

    pub(super) fn worker(&self) -> TeamMemberRef {
        TeamMemberRef::of(self.account, self.provider)
    }

    pub(super) fn named(&self) -> TeamMemberName {
        TeamMemberName {
            worker: self.worker(),
            name: self.worker_name.clone(),
        }
    }

    /// As what the goal leaves.
    pub(super) fn left(&self) -> Left {
        Left {
            account: self.account,
            provider: self.provider,
            card: self.name.clone(),
            name: self.worker_name.clone(),
        }
    }
}

pub(super) enum Choice {
    Take(Lead),
    /// It came to this one, whose usage is used up, and leaves it for the next account's.
    Leave(Lead),
    Wait(CrewGoalWaiting),
}

/// Where the cards are tried from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Order {
    First,
    /// The card the person asked for, then the others in order.
    Card(String),
    /// The lead that ran it last, then the others in order.
    From(TeamMemberRef),
    /// The one after the lead it leaves, which comes last.
    After(TeamMemberRef),
    /// The card a switch planned ahead goes to, then as [`Order::After`] the lead it leaves.
    To(String, TeamMemberRef),
}

impl Order {
    /// The lead the goal is with.
    fn own(&self) -> Option<&TeamMemberRef> {
        match self {
            Self::First | Self::Card(_) => None,
            Self::From(worker) | Self::After(worker) | Self::To(_, worker) => Some(worker),
        }
    }

    /// Where to go on once `lead`, which it came to, could not start.
    pub(super) fn past(self, lead: &Lead) -> Self {
        match self {
            // It is with nobody yet: along the cards as before, `lead` passed over by now.
            Self::First => Self::First,
            Self::Card(_) | Self::From(_) | Self::After(_) | Self::To(..) => {
                Self::After(lead.worker())
            }
        }
    }
}

/// What the goal needs of its lead.
#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub(super) goal: &'a LeadGoal,
    /// The project's folders now: one of them may be given to a lead.
    pub(super) folders: &'a [String],
}

/// Why one card cannot take it now, and until when if that is known.
struct Blocked {
    reason: CrewGoalWaitReason,
    until: Option<Timestamp>,
    detail: Option<String>,
    why: Option<CrewGoalWaitWhy>,
    wider: Option<CrewWiderFolder>,
}

impl Blocked {
    fn because(reason: CrewGoalWaitReason) -> Self {
        Self {
            reason,
            until: None,
            detail: None,
            why: None,
            wider: None,
        }
    }

    /// Whether it is at a usage limit.
    fn is_resting(&self) -> bool {
        self.reason == CrewGoalWaitReason::Resting
    }
}

/// Whether a goal goes on with `provider`'s agent when nobody asked for it, as at a limit.
fn moves_by_itself_to(provider: Provider) -> bool {
    match provider {
        Provider::Claude => true,
        Provider::Codex => false,
    }
}

/// Whether the goal may go to `lead`, one of `leads`, which stand in `order`. One it does not
/// move to by itself has it where it is that one's already, or where the person put it: they asked
/// for it, or all before it, the goal's own lead among them, are off by what they did (`is_off`).
/// A new goal, which is with nobody, goes past a lead it would move to by itself as well.
fn may_go_to(lead: &Lead, leads: &[Lead], order: &Order, is_off: impl Fn(&Lead) -> bool) -> bool {
    let own = order.own();
    let is_own = |lead: &Lead| own == Some(&lead.worker());
    if moves_by_itself_to(lead.provider) || is_own(lead) {
        return true;
    }
    let is_new = *order == Order::First;
    leads
        .iter()
        .take_while(|before| before.card != lead.card)
        .chain(leads.iter().filter(|other| is_own(other)))
        .all(|before| is_off(before) || (is_new && moves_by_itself_to(before.provider)))
}

/// The lead cards in the order to try.
fn in_order(cards: &[CrewMember], order: &Order) -> Vec<Lead> {
    let leads: Vec<Lead> = cards.iter().filter_map(Lead::of).collect();
    let first = |at: Option<usize>| match at {
        Some(at) => leads[at..]
            .iter()
            .take(1)
            .chain(&leads[..at])
            .chain(&leads[at + 1..])
            .cloned()
            .collect(),
        None => leads.clone(),
    };
    match order {
        Order::First => leads,
        Order::Card(card) => first(leads.iter().position(|lead| lead.card == *card)),
        Order::From(worker) => first(leads.iter().position(|lead| lead.worker() == *worker)),
        Order::After(worker) => {
            let at = leads.iter().position(|lead| lead.worker() == *worker);
            let after = at.map_or(0, |at| at + 1);
            let (others, own): (Vec<Lead>, Vec<Lead>) = leads[after..]
                .iter()
                .chain(&leads[..after])
                .cloned()
                .partition(|lead| lead.worker() != *worker);
            others.into_iter().chain(own).collect()
        }
        Order::To(card, worker) => {
            let after = Order::After(worker.clone());
            let (to, others): (Vec<Lead>, Vec<Lead>) = in_order(cards, &after)
                .into_iter()
                .partition(|lead| lead.card == *card);
            to.into_iter().chain(others).collect()
        }
    }
}

impl Leads {
    /// Who takes `slot`'s goal now, trying `cards` in `order`, the `next` accounts' before the
    /// others; the one chosen is the goal's.
    pub(super) async fn choose(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        wanted: &Wanted<'_>,
        cards: &[CrewMember],
        order: &Order,
        next: &mut NextAccounts<'_>,
    ) -> Choice {
        let now = Timestamp::now();
        let mut soonest: Option<(Lead, Blocked)> = None;
        // Said whoever it waits for: with it, another could take the goal at once.
        let mut wider: Option<CrewWiderFolder> = None;
        let leads = in_order(cards, order);
        let is_off = |lead: &Lead| lead.is_held_by_person || account::is_lead_gone(daemon, lead);
        for mut lead in next.first(&leads, order) {
            let is_next = next.is_open(&lead);
            let may_go = may_go_to(&lead, &leads, order, is_off);
            if !may_go && !is_next {
                continue;
            }
            if lead.engine.is_none() {
                lead.engine = account::last_engine(daemon, wanted.goal, &lead).await;
            }
            let blocked = self.blocked(daemon, &lead, wanted, now).await;
            if is_next && self.is_used_up(&lead, blocked.as_ref()) {
                next.pass(&lead);
                if !may_go {
                    continue;
                }
            }
            let blocked = match blocked {
                None if self.claim(slot, &lead) => return Choice::Take(lead),
                None => Blocked::because(CrewGoalWaitReason::SeatsFull),
                Some(blocked) => blocked,
            };
            if blocked.is_resting() && next.leaves(&lead) {
                return Choice::Leave(lead);
            }
            wider = wider.or_else(|| blocked.wider.clone());
            // The goal waits for its own lead, not for one the person did not put it to.
            if !may_go {
                continue;
            }
            let is_sooner = match (&soonest, blocked.until) {
                (None, _) => true,
                (Some((_, earlier)), Some(until)) => earlier.until.is_none_or(|at| until < at),
                (Some(_), None) => false,
            };
            if is_sooner {
                soonest = Some((lead, blocked));
            }
        }
        Choice::Wait(match soonest {
            Some((lead, blocked)) => CrewGoalWaiting {
                reason: blocked.reason,
                worker: Some(lead.named()),
                until: blocked.until,
                detail: blocked.detail,
                why: blocked.why,
                short: None,
                wider,
            },
            None => CrewGoalWaiting {
                reason: CrewGoalWaitReason::NoLead,
                worker: None,
                until: None,
                detail: None,
                why: None,
                short: None,
                wider: None,
            },
        })
    }

    /// Another lead than `from` that `slot`'s goal could go on with by itself now, and that has
    /// not nearly used up a window either: card `first` if it can, else the first after `from`,
    /// the next accounts' before the others, in the cards' order. Its seat is held for the goal's
    /// switch planned ahead (`bind_seat`).
    pub(super) async fn spare(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        from: &TeamMemberRef,
        first: Option<&str>,
    ) -> Option<Lead> {
        let goal = self.core.goal(&slot.goal)?;
        let cards = self.core.leads(&goal.project);
        let folders = self.core.folders(&goal.project);
        let wanted = Wanted {
            goal: &goal,
            folders: &folders,
        };
        let now = Timestamp::now();
        let order = match first {
            Some(card) => Order::To(card.to_owned(), from.clone()),
            None => Order::After(from.clone()),
        };
        let next = self.next_accounts_after(&goal, &cards, from);
        for mut lead in next.first(&in_order(&cards, &order), &order) {
            let may_go = moves_by_itself_to(lead.provider) || next.is_open(&lead);
            if lead.worker() == *from || !may_go {
                continue;
            }
            if lead.engine.is_none() {
                lead.engine = account::last_engine(daemon, &goal, &lead).await;
            }
            let blocked = self.blocked(daemon, &lead, &wanted, now).await;
            let is_free = blocked.is_none() && !self.is_nearly_full(&lead);
            if is_free && self.bind_seat(slot, &lead) {
                return Some(lead);
            }
        }
        None
    }

    fn is_nearly_full(&self, lead: &Lead) -> bool {
        nearly_full(&self.core.usage(&lead.worker(), lead.engine)).is_some()
    }

    /// Whether a goal that left another account for its usage finds the same here.
    fn is_used_up(&self, lead: &Lead, blocked: Option<&Blocked>) -> bool {
        match blocked {
            Some(blocked) => blocked.is_resting(),
            None => self.is_nearly_full(lead),
        }
    }

    async fn blocked(
        &self,
        daemon: &Daemon,
        lead: &Lead,
        wanted: &Wanted<'_>,
        now: Timestamp,
    ) -> Option<Blocked> {
        if account::is_lead_gone(daemon, lead) {
            return Some(Blocked {
                detail: Some(format!("{} is gone", lead.worker_name)),
                why: Some(CrewGoalWaitWhy::Gone),
                ..Blocked::because(CrewGoalWaitReason::Unavailable)
            });
        }
        if lead.is_held {
            return Some(Blocked::because(CrewGoalWaitReason::Held));
        }
        if let Some(problem) = account::trouble(daemon, lead) {
            return Some(Blocked::because(match problem {
                CrewProblem::NeedsAuthorization => CrewGoalWaitReason::NeedsAuthorization,
                _ => CrewGoalWaitReason::SignedOut,
            }));
        }
        let key = account::key(daemon, lead);
        let resting = self.core.resting(&lead.worker(), lead.engine);
        // The core knows a limit that is over before its time: the person ended the rest.
        if resting.is_none() {
            self.book.forget_limit(key);
        }
        if let Some(away) = self.book.away(key, now) {
            return Some(Blocked {
                reason: match away.cause {
                    TeamHandoverCause::SignInEnded => CrewGoalWaitReason::SignedOut,
                    TeamHandoverCause::Unavailable => CrewGoalWaitReason::Unavailable,
                    _ => CrewGoalWaitReason::Resting,
                },
                until: Some(away.until),
                detail: away.detail,
                why: None,
                wider: None,
            });
        }
        if let Some(until) = resting {
            return Some(Blocked {
                until,
                ..Blocked::because(CrewGoalWaitReason::Resting)
            });
        }
        let folder = &wanted.goal.folder;
        match share::access(daemon, lead.account, folder, wanted.folders).await {
            share::Access::Writable | share::Access::Shareable => None,
            share::Access::Wider(folder, path) => Some(Blocked {
                detail: Some(share::wider(&path).words),
                why: Some(CrewGoalWaitWhy::WiderFolder),
                wider: Some(CrewWiderFolder {
                    folder,
                    path,
                    account: lead.account,
                    name: lead.worker_name.clone(),
                }),
                ..Blocked::because(CrewGoalWaitReason::FolderNotShared)
            }),
            share::Access::Refused(why) => Some(Blocked {
                detail: Some(why.words),
                why: why.why,
                ..Blocked::because(CrewGoalWaitReason::FolderNotShared)
            }),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use cm_proto::{TeamRoleAvatar, TeamRolePreset};

    use super::*;

    pub(in crate::crew::lead) fn card(id: &str, name: &str, worker: TeamMemberRef) -> CrewMember {
        CrewMember {
            id: id.into(),
            name: name.into(),
            avatar: avatar(),
            worker,
            worker_name: format!("{name}'s account"),
            is_lead: true,
            model: None,
            effort: None,
            tier: None,
            seats: 2,
            note: None,
            engine: None,
            is_held: false,
            spec_template: Vec::new(),
            handbook_sections: Vec::new(),
            held_by: None,
            is_verifier: false,
        }
    }

    fn avatar() -> TeamRoleAvatar {
        TeamRolePreset::Lead.default_avatar()
    }

    fn names(leads: Vec<Lead>) -> Vec<String> {
        leads.into_iter().map(|lead| lead.name).collect()
    }

    #[test]
    fn tries_cards_in_order_and_after_a_change_the_next_one_round() {
        let (work, personal, third) = (
            InstanceId::generate(),
            InstanceId::generate(),
            InstanceId::generate(),
        );
        let cards = [
            card("mwork1", "Work", TeamMemberRef::Account(work)),
            card("mcodex", "Codex", TeamMemberRef::Agent("codex".into())),
            card("mpers1", "Personal", TeamMemberRef::Account(personal)),
            card("mthird", "Third", TeamMemberRef::Account(third)),
        ];
        let order = |order: Order| names(in_order(&cards, &order));
        assert_eq!(order(Order::First), ["Work", "Personal", "Third"]);
        let account = TeamMemberRef::Account;
        assert_eq!(
            order(Order::After(account(personal))),
            ["Third", "Work", "Personal"]
        );
        assert_eq!(
            order(Order::After(account(InstanceId::generate()))),
            ["Work", "Personal", "Third"],
            "one no longer there starts from the first"
        );
        assert_eq!(
            order(Order::From(account(personal))),
            ["Personal", "Work", "Third"],
            "the lead that ran it goes on with it"
        );
        assert_eq!(
            order(Order::Card("mthird".into())),
            ["Third", "Work", "Personal"],
            "the one the person asked for"
        );
        assert_eq!(
            order(Order::Card("mcodex".into())),
            ["Work", "Personal", "Third"],
            "an agent never leads"
        );
        assert_eq!(
            order(Order::To("mthird".into(), account(work))),
            ["Third", "Personal", "Work"],
            "a switch planned ahead goes to its card, and leaves the account it leaves last"
        );
        assert_eq!(
            order(Order::To("mgone".into(), account(work))),
            ["Personal", "Third", "Work"],
            "a card no longer there is as any change of leads"
        );
    }

    #[test]
    fn an_account_on_two_cards_is_left_for_another_account_first() {
        let (work, personal) = (InstanceId::generate(), InstanceId::generate());
        let cards = [
            card("mwork1", "Work", TeamMemberRef::Account(work)),
            card("mpers1", "Personal", TeamMemberRef::Account(personal)),
            card("mwork2", "Work again", TeamMemberRef::Account(work)),
        ];
        assert_eq!(
            names(in_order(
                &cards,
                &Order::After(TeamMemberRef::Account(work))
            )),
            ["Personal", "Work again", "Work"],
            "the account it leaves comes last, on either card"
        );
    }

    /// An account with both, a Claude of another, and a third account's Codex.
    fn mixed() -> ([CrewMember; 4], [InstanceId; 3]) {
        let [work, personal, third] = std::array::from_fn(|_| InstanceId::generate());
        let cards = [
            card("mwork1", "Work", TeamMemberRef::Account(work)),
            card("mwork2", "Work Codex", TeamMemberRef::Codex(work)),
            card("mpers1", "Personal", TeamMemberRef::Account(personal)),
            card("mthird", "Third Codex", TeamMemberRef::Codex(third)),
        ];
        (cards, [work, personal, third])
    }

    /// Who may take a goal in `order`, one after another, while those `off` are off by what the
    /// person did.
    fn open_to(cards: &[CrewMember], order: &Order, off: &[&str]) -> Vec<String> {
        let leads = in_order(cards, order);
        let is_off = |lead: &Lead| off.contains(&lead.name.as_str());
        let open = leads
            .iter()
            .filter(|lead| may_go_to(lead, &leads, order, is_off));
        names(open.cloned().collect())
    }

    #[test]
    fn an_accounts_two_agents_are_two_leads() {
        let (cards, [work, ..]) = mixed();
        let order = |order: Order| names(in_order(&cards, &order));
        assert_eq!(
            order(Order::First),
            ["Work", "Work Codex", "Personal", "Third Codex"]
        );
        assert_eq!(
            order(Order::From(TeamMemberRef::Codex(work))),
            ["Work Codex", "Work", "Personal", "Third Codex"]
        );
        assert_eq!(
            order(Order::After(TeamMemberRef::Codex(work))),
            ["Personal", "Third Codex", "Work", "Work Codex"],
            "only the one it leaves comes last"
        );
        let lead = Lead::of(&cards[1]).unwrap();
        assert_eq!(lead.worker(), TeamMemberRef::Codex(work));
        assert_eq!(lead.named().worker, lead.worker());
        assert_eq!(lead.left().worker(), lead.worker());
    }

    #[test]
    fn a_goal_goes_on_by_itself_with_a_claude_only() {
        let (cards, [work, personal, _]) = mixed();
        let open = |order: Order, off: &[&str]| open_to(&cards, &order, off);
        let claude = Order::From(TeamMemberRef::Account(work));
        assert_eq!(open(claude, &[]), ["Work", "Personal"]);
        let codex = Order::From(TeamMemberRef::Codex(work));
        assert_eq!(open(codex, &[]), ["Work Codex", "Work", "Personal"]);
        for order in [
            Order::After(TeamMemberRef::Codex(work)),
            Order::To("mpers1".into(), TeamMemberRef::Codex(work)),
        ] {
            assert_eq!(
                open(order, &["Work", "Personal"]),
                ["Personal", "Work", "Work Codex"],
                "never from one Codex to the next, with no Claude left either"
            );
        }
        assert_eq!(
            open(Order::After(TeamMemberRef::Account(personal)), &[]),
            ["Work", "Personal"],
            "nor to a Codex, from a Claude at its limit"
        );
    }

    #[test]
    fn a_goal_goes_to_a_codex_the_person_put_it_to() {
        let (cards, [work, ..]) = mixed();
        let open = |order: Order, off: &[&str]| open_to(&cards, &order, off);
        assert_eq!(
            open(Order::Card("mthird".into()), &[]),
            ["Third Codex", "Work", "Personal"],
            "asked for"
        );
        let claude = Order::From(TeamMemberRef::Account(work));
        assert_eq!(
            open(claude.clone(), &["Work"]),
            ["Work", "Work Codex", "Personal"],
            "next to one they hold, or removed"
        );
        assert_eq!(
            open(claude, &["Work", "Work Codex", "Personal"]),
            ["Work", "Work Codex", "Personal", "Third Codex"]
        );
        let after = Order::After(TeamMemberRef::Codex(work));
        assert_eq!(
            open(after, &["Work Codex", "Personal"]),
            ["Personal", "Third Codex", "Work", "Work Codex"],
            "once they hold the lead it leaves"
        );
        let gone = Order::From(TeamMemberRef::Codex(InstanceId::generate()));
        assert_eq!(
            open_to(&cards[1..2], &gone, &[]),
            ["Work Codex"],
            "once its own card is none of the project's any more"
        );
    }

    #[test]
    fn a_new_goal_goes_along_the_cards_but_never_from_one_codex_to_the_next() {
        let (cards, _) = mixed();
        assert_eq!(
            open_to(&cards, &Order::First, &[]),
            ["Work", "Work Codex", "Personal"]
        );
        assert_eq!(
            open_to(&cards, &Order::First, &["Work Codex"]),
            ["Work", "Work Codex", "Personal", "Third Codex"]
        );
        let lead = Lead::of(&cards[1]).unwrap();
        assert_eq!(
            Order::First.past(&lead),
            Order::First,
            "one that could not start is passed over for that"
        );
        for order in [
            Order::Card("mwork2".into()),
            Order::From(lead.worker()),
            Order::After(TeamMemberRef::Account(lead.account)),
        ] {
            assert_eq!(order.past(&lead), Order::After(lead.worker()));
        }
    }

    #[test]
    fn a_card_a_plugin_holds_was_not_put_away_by_the_person() {
        let (mut cards, _) = mixed();
        cards[0].is_held = true;
        assert!(Lead::of(&cards[0]).unwrap().is_held_by_person);
        cards[0].held_by = Some(cm_proto::PluginActor {
            id: "p1".into(),
            slug: "quiet-hours".into(),
            name: "Quiet hours".into(),
        });
        let lead = Lead::of(&cards[0]).unwrap();
        assert!(lead.is_held && !lead.is_held_by_person);
    }
}
