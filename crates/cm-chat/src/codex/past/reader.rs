//! A conversation's past as viewers read it: pages from the newest item back, and the texts the
//! items hold only a part of. It comes from the official server, or from what was kept of it for
//! when there is none; either way a page ends where the one before it goes on, by ids alone.

use std::collections::HashMap;

use cm_chat_proto::limits::MAX_PAGE_ITEMS;
use cm_chat_proto::{ChatItem, ItemTextPage, Timestamp};
use serde_json::{Value, json};

use super::chosen::Chosen;
use super::official::{self, Ask, Behind, Side, Sought};
use super::place::PastPlace;
use super::shown::ShownTurn;
use super::shown_turns;
use super::stretch::{Spot, Stretch};
use super::whole::{ends_within_a_review, is_half_of};
use crate::codex::rows::row_id;
use crate::codex::wire::text;
use crate::conversation::text_page;
use crate::conversation::view::shown_text;

/// Turns read at a time at first, and at most: a few long ones fill a page already.
const FIRST_TURNS: usize = 5;
const MAX_TURNS: usize = 20;
/// At most where all of them are wanted.
const MAX_TURNS_TO_KEEP: usize = 100;
/// Of turns and rows it is remembered where they stand, for up to so many.
const MAX_KNOWN: usize = 10_000;
/// How far back an item is looked for whose turn nobody knows, in reads.
const MAX_SEARCH: usize = 100;

/// A page of a conversation's past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastPage {
    /// Oldest first, `order` counting from 0.
    pub items: Vec<ChatItem>,
    /// What [`Past::page`] gives the page before this one by; none where the conversation began.
    pub earlier: Option<String>,
}

/// What came of a conversation since some of its turns were kept ([`Past::since`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Since {
    /// Oldest first, all of them over.
    pub turns: Vec<ShownTurn>,
    /// The kept turn they follow, by the id that was known; none where there is none any more.
    pub after: Option<String>,
    /// There are older ones, for which there was no room.
    pub is_cut: bool,
    /// The newest turn goes on, and is not among them.
    pub is_running: bool,
    /// Since when it does, where the server says so.
    pub running_since: Option<Timestamp>,
}

/// One conversation's past.
#[derive(Debug)]
pub struct Past {
    thread: String,
    /// The turns read last, around the page given last.
    stretch: Stretch,
    /// The turn the stretch goes on behind, before anything of it was read.
    left: Option<Value>,
    /// Where the history goes on behind turns that were read.
    behind: HashMap<String, Behind>,
    /// The turns of the rows that were read.
    turn_of: HashMap<String, String>,
    /// How many turns to read next, and at most.
    pace: usize,
    max_pace: usize,
    /// Whether the server may open a conversation that it keeps no index of.
    opens: bool,
    /// There is no server to ask: the stretch is all of it.
    is_kept: bool,
    /// The item whose text was asked for last, and that text: it goes out in pieces.
    asked: Option<(String, String)>,
}

impl Past {
    /// The past of the official conversation `thread`, of which nothing was read.
    pub fn new(thread: &str) -> Self {
        Self {
            thread: thread.to_owned(),
            stretch: Stretch::from(Behind::Newest),
            left: None,
            behind: HashMap::new(),
            turn_of: HashMap::new(),
            pace: FIRST_TURNS,
            max_pace: MAX_TURNS,
            opens: true,
            is_kept: false,
            asked: None,
        }
    }

    /// The past of `thread` as it was kept, oldest first: nobody is asked for any more of it.
    /// `is_cut` says that there were older turns, for which there was no room.
    pub fn kept(thread: &str, turns: Vec<ShownTurn>, is_cut: bool) -> Self {
        let mut past = Self::new(thread);
        past.is_kept = true;
        past.stretch.behind = if is_cut {
            Behind::Unkept
        } else {
            Behind::Nothing
        };
        for turn in turns.into_iter().rev() {
            past.stretch.push(turn);
        }
        past
    }

    /// Whether the server may open the conversation where it keeps no index of it, as it does
    /// unless this is said: never one that somebody is about to open with settings of its own.
    pub fn may_open(&mut self, may: bool) {
        self.opens = may;
    }

    /// About how much of the conversation it holds.
    pub fn approx_bytes(&self) -> usize {
        let asked = self.asked.as_ref().map_or(0, |(_, text)| text.len());
        self.stretch.bytes() + asked
    }

    /// Up to `limit` items before `place`, or the newest; none where there is no such place, or
    /// where what comes before it was not kept.
    pub fn page<E>(
        &mut self,
        place: Option<&str>,
        limit: Option<u32>,
        ask: &mut Ask<'_, E>,
    ) -> Result<Option<PastPage>, E> {
        let spot = match place.map(PastPlace::parse) {
            None => Some(self.newest()),
            Some(place) => self.find(&place, ask)?,
        };
        let Some(mut spot) = spot else {
            return Ok(None);
        };
        let mut chosen = Chosen::new(limit.unwrap_or(MAX_PAGE_ITEMS).min(MAX_PAGE_ITEMS));
        while !chosen.is_full {
            let Some(turn) = self.stretch.turn(spot.turn) else {
                if !self.read_on(ask)? {
                    break;
                }
                continue;
            };
            let left = chosen.take(turn, spot.items);
            spot = if left > 0 {
                Spot {
                    items: left,
                    ..spot
                }
            } else {
                Spot::whole(spot.turn + 1)
            };
        }
        if chosen.oldest.is_none() && self.stretch.behind == Behind::Unkept {
            return Ok(None);
        }
        let earlier = chosen.oldest.take().filter(|_| self.stretch.has_more(spot));
        if !self.is_kept {
            // The turn that names the next place stays.
            self.stretch.let_go(spot.turn.saturating_sub(1));
        }
        Ok(Some(PastPage {
            items: chosen.items(),
            earlier: earlier.map(|place| place.to_string()),
        }))
    }

    /// The turns after the newest that `is_known`, to be kept: the newest of them, as far as
    /// `room` goes in bytes. Nothing is opened for it: what is open goes on as it was opened.
    /// What is in them is read once one of them is over.
    pub fn since<E>(
        &mut self,
        is_known: &dyn Fn(&str) -> bool,
        room: usize,
        ask: &mut Ask<'_, E>,
    ) -> Result<Since, E> {
        self.max_pace = MAX_TURNS_TO_KEEP;
        self.may_open(false);
        let mut ahead = official::ahead(&self.thread, is_known, ask)?;
        if !ahead.has_ended {
            return Ok(Since {
                after: ahead.known,
                is_running: ahead.is_running,
                running_since: ahead.running_since,
                ..Since::default()
            });
        }
        if ahead.known.is_some() {
            self.pace = ahead.turns.len();
        }
        self.begin_at(Behind::Newest);
        let mut since = Since::default();
        let mut taken = 0;
        'reading: while self.read_on(ask)? {
            for (turn, bytes) in self.stretch.take() {
                since.after = turn.ids.iter().find(|id| is_known(id)).cloned();
                if since.after.is_some() {
                    break 'reading;
                }
                ahead.turns.retain(|id| !turn.ids.contains(id));
                if turn.is_running {
                    since.is_running = true;
                    since.running_since = ahead.running_since;
                    continue;
                }
                taken += bytes;
                if taken > room && !since.turns.is_empty() {
                    since.is_cut = true;
                    break 'reading;
                }
                since.turns.push(turn);
            }
            // The one that is known comes next: it need not be read for that.
            if ahead.turns.is_empty() && ahead.known.is_some() {
                since.after = ahead.known.take();
                break;
            }
        }
        since.turns.reverse();
        Ok(since)
    }

    /// Item `item`. `near` is the turn it is in, for whoever knows.
    pub fn item<E>(
        &mut self,
        item: &str,
        near: Option<&str>,
        ask: &mut Ask<'_, E>,
    ) -> Result<Option<ChatItem>, E> {
        Ok(self.look_up(item, near, ask)?.map(|(item, _)| item))
    }

    /// The whole text of item `item` from `offset` on (`chat.itemText`), as [`Self::item`] finds
    /// it; none of an item without a text.
    pub fn text<E>(
        &mut self,
        item: &str,
        near: Option<&str>,
        offset: u32,
        ask: &mut Ask<'_, E>,
    ) -> Result<Option<ItemTextPage>, E> {
        let is_asked = |(asked, _): &(String, String)| asked == item;
        if offset == 0 || !self.asked.as_ref().is_some_and(is_asked) {
            let found = self.look_up(item, near, ask)?;
            let text = found.and_then(|(item, full)| {
                full.or_else(|| shown_text(&item.body).map(str::to_owned))
            });
            self.asked = text.map(|text| (item.to_owned(), text));
        }
        let text = self.asked.as_ref().map(|(_, text)| text.as_str());
        Ok(text.map(|text| text_page(text, offset)))
    }

    /// The official item that item `item` shows, and the turn it is in; none of a conversation
    /// as it was kept.
    pub(super) fn official_item<E>(
        &mut self,
        item: &str,
        ask: &mut Ask<'_, E>,
    ) -> Result<Option<(String, Value)>, E> {
        if self.is_kept {
            return Ok(None);
        }
        let known = self.turn_of.get(item).cloned();
        let mut turn = known.or_else(|| turn_in(item).map(str::to_owned));
        if turn.is_none() {
            self.search(item, ask)?;
            turn = self.turn_of.get(item).cloned();
        }
        let Some(turn) = turn else {
            return Ok(None);
        };
        let items = official::items(&self.thread, &turn, ask)?;
        let is_it = |one: &Value| text(one, "id").is_some_and(|id| row_id(id, &turn) == item);
        let found = items.into_iter().find(is_it);
        Ok(found.map(|found| (turn, found)))
    }

    fn newest(&mut self) -> Spot {
        if !self.is_kept {
            self.begin_at(Behind::Newest);
        }
        Spot::whole(0)
    }

    fn begin_at(&mut self, behind: Behind) {
        self.stretch = Stretch::from(behind);
        self.left = None;
    }

    /// What comes before `place`, which is looked for unless it is among what was read last.
    fn find<E>(&mut self, place: &PastPlace, ask: &mut Ask<'_, E>) -> Result<Option<Spot>, E> {
        let found = self.stretch.find(place);
        if self.is_kept {
            return Ok(found.or_else(|| self.stretch.before_a_later(place)));
        }
        if found.is_some() {
            return Ok(found);
        }
        match place {
            PastPlace::Turn(turn) => self.find_turn(turn, ask),
            PastPlace::Row { turn, row } => {
                let turn = turn.as_ref().or_else(|| self.turn_of.get(row)).cloned();
                let Some(turn) = turn else {
                    self.search(row, ask)?;
                    return Ok(self.stretch.find(place));
                };
                let from = match official::seek(&self.thread, &turn, Side::Around, ask)? {
                    Sought::There(_, from) => from,
                    Sought::Later => return Ok(Some(self.newest())),
                    Sought::Nowhere => return Ok(None),
                };
                self.begin_at(from);
                let place = PastPlace::Row {
                    turn: Some(turn),
                    row: row.clone(),
                };
                loop {
                    if let Some(spot) = self.stretch.find(&place) {
                        // The turn that was read first may be half of another review.
                        return Ok(Some(self.stretch.begin_with(spot)));
                    }
                    if !self.read_on(ask)? {
                        return Ok(None);
                    }
                }
            }
        }
    }

    /// What comes before turn `turn`, none of what was read last.
    fn find_turn<E>(&mut self, turn: &str, ask: &mut Ask<'_, E>) -> Result<Option<Spot>, E> {
        if let Some(behind) = self.behind.get(turn).cloned() {
            self.begin_at(behind);
            return Ok(Some(Spot::whole(0)));
        }
        match official::seek(&self.thread, turn, Side::Behind, ask)? {
            Sought::There(turn, behind) => {
                self.begin_at(behind);
                self.left = Some(turn);
                Ok(Some(Spot::whole(0)))
            }
            Sought::Later => Ok(Some(self.newest())),
            Sought::Nowhere => Ok(None),
        }
    }

    /// Reads back from the newest turn until row `row` is there, as far as that is sensible.
    fn search<E>(&mut self, row: &str, ask: &mut Ask<'_, E>) -> Result<(), E> {
        self.begin_at(Behind::Newest);
        let is_there = |turn: &ShownTurn| turn.find(row).is_some();
        let mut looked_at = 0;
        for _ in 0..MAX_SEARCH {
            if !self.read_on(ask)? {
                break;
            }
            if self.stretch.turns().skip(looked_at).any(is_there) {
                break;
            }
            self.stretch.let_go(self.stretch.len());
            looked_at = self.stretch.len();
        }
        Ok(())
    }

    /// Reads the turns behind those held; whether there were any.
    fn read_on<E>(&mut self, ask: &mut Ask<'_, E>) -> Result<bool, E> {
        let from = self.stretch.behind.clone();
        if self.is_kept || from == Behind::Nothing {
            return Ok(false);
        }
        let has_newest = from == Behind::Newest;
        let mut read = official::turns(&self.thread, &from, self.pace, ask)?;
        let is_unknown = self.opens && has_newest && read.turns.is_empty();
        if is_unknown && official::open_up(&self.thread, ask) {
            read = official::turns(&self.thread, &from, self.pace, ask)?;
        }
        self.pace = if read.was_cut {
            (self.pace / 2).max(1)
        } else {
            (self.pace * 2).min(self.max_pace)
        };
        let mut turns = read.turns;
        let mut behind = read.behind;
        // Both halves of a review go into one page.
        while ends_within_a_review(&turns) && behind != Behind::Nothing {
            let one = official::turns(&self.thread, &behind, 1, ask)?;
            behind = one.behind;
            if one.turns.is_empty() {
                break;
            }
            turns.extend(one.turns);
        }
        let has_any = !turns.is_empty();
        if let Some(left) = self.left.take() {
            let is_of_it =
                |turn: &Value| turn.get("id") == left.get("id") || is_half_of(turn, &left);
            let own = turns.iter().take_while(|turn| is_of_it(turn)).count();
            turns.drain(..own);
        }
        turns.reverse();
        let shown = shown_turns(&turns, has_newest);
        self.note(&shown, &behind);
        for turn in shown.into_iter().rev() {
            self.stretch.push(turn);
        }
        let goes_on = has_any && behind != from;
        self.stretch.behind = if goes_on { behind } else { Behind::Nothing };
        Ok(has_any)
    }

    /// Remembers where `turns`, oldest first, stand: the history goes on `behind` them.
    fn note(&mut self, turns: &[ShownTurn], behind: &Behind) {
        if self.turn_of.len() > MAX_KNOWN || self.behind.len() > MAX_KNOWN {
            self.turn_of.clear();
            self.behind.clear();
        }
        if let Some(oldest) = turns.first() {
            let ids = oldest.ids.iter().cloned();
            self.behind.extend(ids.map(|id| (id, behind.clone())));
        }
        for turn in turns {
            let Some(id) = turn.ids.first() else { continue };
            let rows = turn.items.iter().map(|item| item.id.clone());
            self.turn_of.extend(rows.map(|row| (row, id.clone())));
        }
    }

    /// Item `item`, with its whole text where it holds only a part of that.
    fn look_up<E>(
        &mut self,
        item: &str,
        near: Option<&str>,
        ask: &mut Ask<'_, E>,
    ) -> Result<Option<(ChatItem, Option<String>)>, E> {
        let is_kept = self.is_kept;
        // One of a turn that ran then may have grown since.
        let found = self
            .stretch
            .turns()
            .filter(|turn| is_kept || !turn.is_running)
            .find_map(|turn| owned(turn, item));
        if found.is_some() || is_kept {
            return Ok(found);
        }
        let known = self.turn_of.get(item).map(String::as_str);
        if let Some(turn) = known.or_else(|| turn_in(item)).or(near) {
            let items = official::items(&self.thread, turn, ask)?;
            // Only what it says is wanted, however its turn stands.
            let turn = json!({ "id": turn, "status": "completed", "items": items });
            let found = shown_turns(&[turn], false);
            if let Some(found) = found.iter().find_map(|turn| owned(turn, item)) {
                return Ok(Some(found));
            }
        }
        self.search(item, ask)?;
        Ok(self.stretch.turns().find_map(|turn| owned(turn, item)))
    }
}

/// The turn a row's id names, where the item's own is too short to tell it from others.
fn turn_in(row: &str) -> Option<&str> {
    let (_, turn) = row.rsplit_once('@')?;
    turn.split('#').next()
}

fn owned(turn: &ShownTurn, item: &str) -> Option<(ChatItem, Option<String>)> {
    let (item, full) = turn.find(item)?;
    Some((item.clone(), full.map(str::to_owned)))
}
