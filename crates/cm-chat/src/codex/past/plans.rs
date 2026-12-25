//! The plans of the past. What became of one the server does not keep: what was said next tells,
//! where that is a yes.

#[cfg(test)]
mod tests;

use cm_chat_proto::{Timestamp, TurnEndReason};

use super::whole::{Placed, WholeTurn};
use crate::codex::ending::reason_of;
use crate::codex::plan;
use crate::codex::rows::{Row, row_id};
use crate::codex::wire::text;

/// The plan a turn came to, by its row, where more is known of it than its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Plan {
    /// Nothing was said since.
    Open(String),
    /// The turn after its own said yes to it.
    Approved(String, Timestamp),
}

impl Plan {
    pub(super) fn open_row(&self) -> Option<&String> {
        match self {
            Self::Open(row) => Some(row),
            Self::Approved(..) => None,
        }
    }

    /// Shows it as it stands, among the `rows` of its turn.
    pub(super) fn show(&self, rows: &mut [Row]) {
        let Self::Approved(row, at) = self else {
            return;
        };
        let row = rows.iter_mut().find(|one| one.id == *row);
        if let Some(row) = row
            && let Some(card) = plan::card_of(&row.body, plan::approved(*at))
        {
            row.body = card;
        }
    }
}

/// Puts each plan among `items`, in the order they began, behind the words it was cut out of,
/// where both began in one moment: the server lists first what ended first, and that is the plan.
/// Words that only follow a plan begin after it.
pub(super) fn put_behind_words(items: &mut [Placed<'_>]) {
    let is = |placed: &Placed<'_>, kind: &str| text(placed.item, "type") == Some(kind);
    let mut place = 1;
    while place < items.len() {
        let (plan, words) = (&items[place - 1], &items[place]);
        if is(plan, "plan") && is(words, "agentMessage") && plan.at == words.at {
            items.swap(place - 1, place);
            // Whatever is said next is of another message.
            place += 1;
        }
        place += 1;
    }
}

/// Says of each of `turns`, oldest first, what became of the plan it came to.
pub(super) fn follow(turns: &mut [WholeTurn<'_>]) {
    if !turns.iter().any(|turn| turn.has("plan")) {
        return;
    }
    let mut open: Option<(usize, String)> = None;
    let mut found: Vec<(usize, Plan)> = Vec::new();
    for (place, turn) in turns.iter().enumerate() {
        let items = turn.items();
        // Nothing was said in one that was stopped right away.
        let Some(first) = items.first() else {
            continue;
        };
        if let Some((of, row)) = open.take()
            && plan::is_yes(first.item)
        {
            let at = first.at.or(turn.started_at());
            let at = at.unwrap_or(Timestamp::UNIX_EPOCH);
            found.push((of, Plan::Approved(row, at)));
        }
        open = plan_of(turn, &items).map(|row| (place, row));
    }
    found.extend(open.map(|(of, row)| (of, Plan::Open(row))));
    for (of, plan) in found {
        if let Some(turn) = turns.get_mut(of) {
            turn.plan = Some(plan);
        }
    }
}

/// The row of the plan `turn` came to, its last one; none unless it went through.
fn plan_of(turn: &WholeTurn<'_>, items: &[Placed<'_>]) -> Option<String> {
    if turn.is_running() || reason_of(turn.turn) != TurnEndReason::Done {
        return None;
    }
    let mut items = items.iter().rev().map(|placed| placed.item);
    let last = items.find(|item| text(item, "type") == Some("plan"))?;
    let id = text(last, "id").filter(|_| plan::is_whole(last))?;
    Some(row_id(id, turn.id))
}
