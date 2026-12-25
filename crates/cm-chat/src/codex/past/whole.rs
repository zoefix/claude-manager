//! Official turns as the conversation went through them. A review is two turns in the history:
//! its own, with its marks, its findings and its end, and the reviewer's, with what the reviewer
//! was told and ran. Live they are one: every item and the end come under the review's own.

use std::collections::HashMap;

use cm_chat_proto::Timestamp;
use serde_json::Value;

use super::in_passing;
use super::plans::{self, Plan};
use crate::codex::in_passing::Asked;
use crate::codex::wire::{list, millis, seconds, text};

/// One turn, from the official turns that hold it.
pub(super) struct WholeTurn<'a> {
    /// The official turn its items came under, live.
    pub(super) id: &'a str,
    /// The official turn that says how it stands.
    pub(super) turn: &'a Value,
    /// A review's other half.
    reviewers: Vec<&'a Value>,
    /// Only the reviewer's half of a review is here: how the review ended may stand in the page
    /// before or after.
    pub(super) is_end_elsewhere: bool,
    /// The plan it came to, once the turns around it are known.
    pub(super) plan: Option<Plan>,
    /// What it asked in passing, by then too.
    pub(super) asked: Vec<Asked>,
}

/// An item at its place in its turn.
pub(super) struct Placed<'a> {
    pub(super) item: &'a Value,
    /// The official turn that holds it.
    pub(super) turn: &'a str,
    pub(super) at: Option<Timestamp>,
}

/// Where a run of official turns may have been cut off between the halves of a review.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cuts {
    pub(super) before_oldest: bool,
    pub(super) behind_newest: bool,
}

impl Cuts {
    /// At neither end: a half that stands there alone never had another.
    pub(super) const NONE: Self = Self {
        before_oldest: false,
        behind_newest: false,
    };
}

/// What an official turn is among those of its page.
enum Part<'a> {
    Whole,
    /// The reviewer's half of a review whose own half is here too.
    Reviewers(&'a str),
    /// The reviewer's half of a review whose own half is not here.
    ReviewersAlone(&'a str),
}

impl<'a> WholeTurn<'a> {
    fn parts(&self) -> impl Iterator<Item = &'a Value> {
        std::iter::once(self.turn).chain(self.reviewers.iter().copied())
    }

    /// The official turns it is, the one its items came under first.
    pub(super) fn ids(&self) -> Vec<String> {
        let others = self
            .parts()
            .filter_map(|part| text(part, "id"))
            .filter(|id| *id != self.id);
        std::iter::once(self.id)
            .chain(others)
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn is_running(&self) -> bool {
        text(self.turn, "status") == Some("inProgress")
    }

    pub(super) fn has(&self, kind: &str) -> bool {
        self.parts().any(|part| has_item(part, kind))
    }

    /// Whether a reviewer was at work in it, also where only that half of it is here.
    pub(super) fn is_review(&self) -> bool {
        self.has("enteredReviewMode") || text(self.turn, "id") != Some(self.id)
    }

    /// Whether it only stopped being told of: one that somebody stopped has an end.
    pub(super) fn is_broken_off(&self) -> bool {
        text(self.turn, "status") == Some("interrupted") && !has_end(self.turn)
    }

    /// Whether the model asks something in it without waiting for the answer.
    pub(super) fn asks(&self) -> bool {
        let mut items = self.parts().flat_map(|part| list(part, "items"));
        items.any(|item| !list(item, "questions").is_empty())
    }

    pub(super) fn started_at(&self) -> Option<Timestamp> {
        self.parts().find_map(|part| seconds(part, "startedAt"))
    }

    /// Its items in the order they began, one without a time right behind the one before it, and
    /// a plan behind the words that led to it. An id that comes again is the same item said anew:
    /// it stays where it was, as last told.
    pub(super) fn items(&self) -> Vec<Placed<'a>> {
        let mut items: Vec<Placed<'a>> = Vec::new();
        let mut places: HashMap<&str, usize> = HashMap::new();
        for part in self.parts() {
            let turn = text(part, "id").unwrap_or(self.id);
            let mut at = None;
            for item in list(part, "items") {
                let Some(id) = text(item, "id") else {
                    continue;
                };
                at = millis(item, "startedAtMs").or(at);
                if let Some(place) = places.get(id) {
                    if let Some(known) = items.get_mut(*place) {
                        known.item = item;
                    }
                    continue;
                }
                places.insert(id, items.len());
                items.push(Placed { item, turn, at });
            }
        }
        items.sort_by_key(|placed| placed.at);
        plans::put_behind_words(&mut items);
        items
    }
}

/// Official `turns`, oldest first, put together.
pub(super) fn whole_turns(turns: &[Value], cuts: Cuts) -> Vec<WholeTurn<'_>> {
    let page: HashMap<&str, &Value> = turns
        .iter()
        .filter_map(|turn| Some((text(turn, "id")?, turn)))
        .collect();
    let mut halves: HashMap<&str, Vec<&Value>> = HashMap::new();
    let mut whole = Vec::new();
    for (place, turn) in turns.iter().enumerate() {
        let Some(id) = text(turn, "id") else {
            continue;
        };
        let (id, is_end_elsewhere) = match part_of(turn, &page) {
            Part::Whole => (id, false),
            Part::Reviewers(review) => {
                halves.entry(review).or_default().push(turn);
                continue;
            }
            // The halves stand side by side, the review's own behind the reviewer's or, in some
            // forks, before it. With other turns on both sides there never was one: the server
            // died on the review, or the fork was made while it ran.
            Part::ReviewersAlone(review) => {
                let is_elsewhere = if place + 1 == turns.len() {
                    cuts.behind_newest
                } else {
                    place == 0 && cuts.before_oldest
                };
                (review, is_elsewhere)
            }
        };
        whole.push(WholeTurn {
            id,
            turn,
            reviewers: Vec::new(),
            is_end_elsewhere,
            plan: None,
            asked: Vec::new(),
        });
    }
    for turn in &mut whole {
        turn.reviewers = halves.remove(turn.id).unwrap_or_default();
    }
    plans::follow(&mut whole);
    in_passing::follow(&mut whole);
    whole
}

/// Whether the oldest of `turns`, the newest first, may be half of a review whose other half is
/// the turn before it.
pub(super) fn ends_within_a_review(turns: &[Value]) -> bool {
    let Some((oldest, newer)) = turns.split_last() else {
        return false;
    };
    let is_other_half = |turn: &Value| are_halves(oldest, turn) || are_halves(turn, oldest);
    let is_reviewers = || review_of(oldest).is_some() && has_item(oldest, "userMessage");
    let is_half = is_review(oldest) || is_reviewers();
    is_half && !newer.last().is_some_and(is_other_half)
}

/// Whether two official turns are one review: what its reviewer did, and its own half.
fn are_halves(reviewers: &Value, own: &Value) -> bool {
    let review = review_of(reviewers).filter(|_| has_item(reviewers, "userMessage"));
    review.is_some() && review == text(own, "id") && is_review(own)
}

/// Whether `older` is one review with the turn right behind it, of which only what it says of
/// itself is known: `newer` has no items here. An older turn that follows from a newer one can
/// only be what a reviewer did.
pub(super) fn is_half_of(older: &Value, newer: &Value) -> bool {
    let is_reviewers = review_of(older).is_some() && review_of(older) == text(newer, "id");
    let is_own = review_of(newer).is_some() && review_of(newer) == text(older, "id");
    is_reviewers || (is_own && is_review(older))
}

fn part_of<'a>(turn: &'a Value, page: &HashMap<&str, &Value>) -> Part<'a> {
    let Some(review) = review_of(turn) else {
        return Part::Whole;
    };
    match page.get(review) {
        Some(root) if is_review(root) => Part::Reviewers(review),
        // A sub-agent's turn names one of another conversation too, but no message opens it.
        None if has_item(turn, "userMessage") => Part::ReviewersAlone(review),
        _ => Part::Whole,
    }
}

/// The review a turn would be the reviewer's half of. Such a half names the review as its root
/// and is never given an end: once the review is over it reads `interrupted`, whichever way that
/// went. A turn the server died on, or that was forked while it ran, has no end either, but is
/// its own root.
fn review_of(turn: &Value) -> Option<&str> {
    let is_open = matches!(text(turn, "status"), Some("interrupted" | "inProgress"));
    let is_open = is_open && !has_end(turn);
    text(turn, "rootTurnId").filter(|root| is_open && text(turn, "id") != Some(*root))
}

fn has_end(turn: &Value) -> bool {
    ["completedAt", "durationMs"]
        .into_iter()
        .any(|key| turn.get(key).is_some_and(|end| !end.is_null()))
}

/// The review's own half: any turn may be the root of others, of work that followed from it.
fn is_review(turn: &Value) -> bool {
    review_of(turn).is_none() && has_item(turn, "enteredReviewMode")
}

fn has_item(turn: &Value, kind: &str) -> bool {
    list(turn, "items")
        .iter()
        .any(|item| text(item, "type") == Some(kind))
}
