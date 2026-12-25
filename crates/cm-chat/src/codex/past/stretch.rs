//! Turns of the past that stand side by side, as far as they were read: the next page and the
//! texts its items hold only a part of come from here.

use std::collections::VecDeque;

use cm_chat_proto::limits::encoded_len;

use super::official::Behind;
use super::place::{PastPlace, is_after};
use super::shown::ShownTurn;

/// What is held of what was read, but for what is yet to be shown.
const MAX_HELD_BYTES: usize = 4 * 1024 * 1024;

/// What comes next, back from the newest: the first `items` of turn number `turn`, then the
/// turns behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Spot {
    pub(super) turn: usize,
    pub(super) items: usize,
}

impl Spot {
    /// All of turn number `turn`, and what is behind it.
    pub(super) fn whole(turn: usize) -> Self {
        Self {
            turn,
            items: usize::MAX,
        }
    }
}

#[derive(Debug)]
pub(super) struct Stretch {
    /// The newest first, each with its bytes.
    turns: VecDeque<(ShownTurn, usize)>,
    bytes: usize,
    pub(super) behind: Behind,
}

impl Stretch {
    /// Nothing yet: it goes on at `behind`.
    pub(super) fn from(behind: Behind) -> Self {
        Self {
            turns: VecDeque::new(),
            bytes: 0,
            behind,
        }
    }

    /// Puts a turn behind the others.
    pub(super) fn push(&mut self, turn: ShownTurn) {
        let texts: usize = turn.texts.values().map(String::len).sum();
        let bytes = texts + encoded_len(&turn.items).unwrap_or(MAX_HELD_BYTES);
        self.bytes += bytes;
        self.turns.push_back((turn, bytes));
    }

    /// The turns it holds, the newest first, each with its bytes: it holds none of them any more,
    /// and goes on behind them.
    pub(super) fn take(&mut self) -> VecDeque<(ShownTurn, usize)> {
        self.bytes = 0;
        std::mem::take(&mut self.turns)
    }

    pub(super) fn len(&self) -> usize {
        self.turns.len()
    }

    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(super) fn turn(&self, turn: usize) -> Option<&ShownTurn> {
        self.turns.get(turn).map(|(turn, _)| turn)
    }

    pub(super) fn turns(&self) -> impl Iterator<Item = &ShownTurn> {
        self.turns.iter().map(|(turn, _)| turn)
    }

    /// What comes before `place`, when that is in here. A turn without the row it once had comes
    /// whole: viewers leave out what they have.
    pub(super) fn find(&self, place: &PastPlace) -> Option<Spot> {
        match place {
            PastPlace::Turn(id) => {
                let turn = self.turns().position(|turn| turn.is(id))?;
                Some(Spot::whole(turn + 1))
            }
            PastPlace::Row { turn: id, row } => {
                let is_there = |turn: &ShownTurn| match id {
                    Some(id) => turn.is(id),
                    None => turn.find(row).is_some(),
                };
                let turn = self.turns().position(is_there)?;
                let items = &self.turn(turn)?.items;
                let items = items.iter().position(|item| item.id == *row);
                Some(items.map_or(Spot::whole(turn), |items| Spot { turn, items }))
            }
        }
    }

    /// Everything, for a place in a turn that began after all of these.
    pub(super) fn before_a_later(&self, place: &PastPlace) -> Option<Spot> {
        let (PastPlace::Turn(later)
        | PastPlace::Row {
            turn: Some(later), ..
        }) = place
        else {
            return None;
        };
        let newest = self.turn(0)?;
        let is_later = newest.ids.iter().all(|id| is_after(later, id));
        is_later.then(|| Spot::whole(0))
    }

    /// Lets go of all that is newer than the turn of `spot`, which has another number then.
    pub(super) fn begin_with(&mut self, spot: Spot) -> Spot {
        let newer = spot.turn.min(self.turns.len());
        self.bytes -= self
            .turns
            .drain(..newer)
            .map(|(_, bytes)| bytes)
            .sum::<usize>();
        Spot { turn: 0, ..spot }
    }

    /// Whether anything comes at `spot`, as far as is known.
    pub(super) fn has_more(&self, spot: Spot) -> bool {
        let is_left = |(place, turn): (usize, &ShownTurn)| {
            !turn.items.is_empty() && (place > spot.turn || spot.items > 0)
        };
        self.turns().enumerate().skip(spot.turn).any(is_left) || self.behind != Behind::Nothing
    }

    /// Lets go of what is newer than turn number `turn`, while there is too much.
    pub(super) fn let_go(&mut self, turn: usize) {
        for _ in 0..turn {
            if self.bytes <= MAX_HELD_BYTES {
                return;
            }
            if let Some((_, bytes)) = self.turns.pop_front() {
                self.bytes -= bytes;
            }
        }
    }
}
