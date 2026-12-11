//! Who runs a goal's conversation: the account that ran it last, else the lead card the person
//! asked for, else the first of the project's lead cards, in their order, that can take it now;
//! after a change of leads, the next one after the one that could not go on (wrapping round).
//! Only accounts lead, since the conversation must go on in the same session. A card cannot
//! take it while the person holds it, or its account is gone, signed out, passed over after a
//! limit, at its limit as the usage readings say, or cannot be given the goal's folder (one
//! that does not have it yet is given it as it takes the goal), or while the card runs as many
//! goals as its seats. The card chosen is the goal's at once ([`super::Leads::claim`]): two
//! goals starting together never both take one card's last seat.

use cm_model::InstanceId;
use cm_proto::{
    ClaudeEngine, CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting, CrewMember, CrewProblem,
    CrewWiderFolder, TeamHandoverCause, TeamMemberName, TeamMemberRef,
};
use jiff::Timestamp;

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
    /// The account's own name.
    pub(super) account_name: String,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    /// Whose sign-in it works with; `None` follows the account's setting.
    pub(super) engine: Option<ClaudeEngine>,
    /// Goals at once.
    pub(super) seats: usize,
    pub(super) is_held: bool,
}

impl Lead {
    pub(super) fn of(card: &CrewMember) -> Option<Self> {
        let TeamMemberRef::Account(account) = card.worker else {
            return None;
        };
        Some(Self {
            card: card.id.clone(),
            name: card.name.clone(),
            account,
            account_name: card.worker_name.clone(),
            model: card.model.clone(),
            effort: card.effort.clone(),
            engine: card.engine,
            seats: card.seats as usize,
            is_held: card.is_held,
        })
    }

    pub(super) fn named(&self) -> TeamMemberName {
        named(self.account, self.account_name.clone())
    }

    /// As what the goal leaves.
    pub(super) fn left(&self) -> Left {
        Left {
            account: self.account,
            card: self.name.clone(),
            name: self.account_name.clone(),
        }
    }
}

pub(super) fn named(account: InstanceId, name: String) -> TeamMemberName {
    TeamMemberName {
        worker: TeamMemberRef::Account(account),
        name,
    }
}

pub(super) enum Choice {
    Take(Lead),
    Wait(CrewGoalWaiting),
}

/// Where the cards are tried from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Order {
    First,
    /// The card the person asked for, then the others in order.
    Card(String),
    /// The account that ran it last, then the others in order.
    From(InstanceId),
    /// The one after the account it leaves, which comes last.
    After(InstanceId),
    /// The card a switch planned ahead goes to, then as [`Order::After`] the account it leaves.
    To(String, InstanceId),
}

/// What the goal needs of its lead.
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
        Order::From(account) => first(leads.iter().position(|lead| lead.account == *account)),
        Order::After(account) => {
            let at = leads.iter().position(|lead| lead.account == *account);
            let after = at.map_or(0, |at| at + 1);
            let (others, own): (Vec<Lead>, Vec<Lead>) = leads[after..]
                .iter()
                .chain(&leads[..after])
                .cloned()
                .partition(|lead| lead.account != *account);
            others.into_iter().chain(own).collect()
        }
        Order::To(card, account) => {
            let (to, others): (Vec<Lead>, Vec<Lead>) = in_order(cards, &Order::After(*account))
                .into_iter()
                .partition(|lead| lead.card == *card);
            to.into_iter().chain(others).collect()
        }
    }
}

impl Leads {
    /// Who takes `slot`'s goal now, trying `cards` in `order`; the one chosen is the goal's.
    pub(super) async fn choose(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        wanted: &Wanted<'_>,
        cards: &[CrewMember],
        order: &Order,
    ) -> Choice {
        let now = Timestamp::now();
        let mut soonest: Option<(Lead, Blocked)> = None;
        // Said whoever it waits for: with it, another could take the goal at once.
        let mut wider: Option<CrewWiderFolder> = None;
        for mut lead in in_order(cards, order) {
            if lead.engine.is_none() {
                lead.engine = account::last_engine(daemon, wanted.goal, lead.account).await;
            }
            let blocked = match self.blocked(daemon, &lead, wanted, now).await {
                None if self.claim(slot, &lead) => return Choice::Take(lead),
                None => Blocked::because(CrewGoalWaitReason::SeatsFull),
                Some(blocked) => blocked,
            };
            wider = wider.or_else(|| blocked.wider.clone());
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

    /// Another lead card than `from`'s account's that could take `slot`'s goal over now, and
    /// whose account is not `nearly_full` either: card `first` if it can, else the first after
    /// `from`, in the cards' order. Its seat is held for the goal's switch planned ahead
    /// (`bind_seat`).
    pub(super) async fn spare(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        from: InstanceId,
        first: Option<&str>,
        nearly_full: impl Fn(&Lead) -> bool,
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
            Some(card) => Order::To(card.to_owned(), from),
            None => Order::After(from),
        };
        for mut lead in in_order(&cards, &order) {
            if lead.account == from {
                continue;
            }
            if lead.engine.is_none() {
                lead.engine = account::last_engine(daemon, &goal, lead.account).await;
            }
            let is_free = self.blocked(daemon, &lead, &wanted, now).await.is_none();
            if is_free && !nearly_full(&lead) && self.bind_seat(slot, &lead) {
                return Some(lead);
            }
        }
        None
    }

    async fn blocked(
        &self,
        daemon: &Daemon,
        lead: &Lead,
        wanted: &Wanted<'_>,
        now: Timestamp,
    ) -> Option<Blocked> {
        if account::is_gone(daemon, lead.account) {
            return Some(Blocked {
                detail: Some(format!("{} is gone", lead.account_name)),
                why: Some(CrewGoalWaitWhy::Gone),
                ..Blocked::because(CrewGoalWaitReason::Unavailable)
            });
        }
        if lead.is_held {
            return Some(Blocked::because(CrewGoalWaitReason::Held));
        }
        if let Some(problem) = account::trouble(daemon, lead.account, lead.engine) {
            return Some(Blocked::because(match problem {
                CrewProblem::NeedsAuthorization => CrewGoalWaitReason::NeedsAuthorization,
                _ => CrewGoalWaitReason::SignedOut,
            }));
        }
        let key = account::key(daemon, lead);
        let resting = self.core.resting(lead.account, lead.engine);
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
                    name: lead.account_name.clone(),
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
        assert_eq!(order(Order::After(personal)), ["Third", "Work", "Personal"]);
        assert_eq!(
            order(Order::After(InstanceId::generate())),
            ["Work", "Personal", "Third"],
            "one no longer there starts from the first"
        );
        assert_eq!(
            order(Order::From(personal)),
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
            order(Order::To("mthird".into(), work)),
            ["Third", "Personal", "Work"],
            "a switch planned ahead goes to its card, and leaves the account it leaves last"
        );
        assert_eq!(
            order(Order::To("mgone".into(), work)),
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
            names(in_order(&cards, &Order::After(work))),
            ["Personal", "Work again", "Work"],
            "the account it leaves comes last, on either card"
        );
    }
}
