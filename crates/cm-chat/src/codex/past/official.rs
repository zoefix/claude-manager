//! What is asked of the official server about a conversation's past. The relay cuts the long texts
//! of an answer that is too long for one line: such a turn is read again item by item, until each
//! is as whole as it can come.

use std::collections::HashSet;

use cm_chat_proto::Timestamp;
use serde_json::{Value, json};

use super::place::is_after;
use super::whole::is_half_of;
use crate::codex::wire::{is_cut, list, seconds, take_over, text};

/// Asks the server one thing.
pub type Ask<'a, E> = dyn FnMut(&str, Value) -> Result<Value, E> + 'a;

/// As many turns as the server lists at once without their items.
const LISTED: usize = 100;
/// Items of one turn read at a time.
const ITEMS: usize = 50;
/// How many of the newest turns are looked at for one that is known: they are read at once if
/// there is none.
const LOOKED_AT: usize = 20;

/// Where the history goes on, back from the newest turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Behind {
    /// With the newest turn there is.
    Newest,
    /// With the turn the server's own cursor leads to.
    Cursor(String),
    /// Nowhere: there it began.
    Nothing,
    /// With turns that were not kept: only the server has those.
    Unkept,
}

impl Behind {
    /// What `page` says of it.
    fn of(page: &Value) -> Self {
        let next = text(page, "nextCursor").map(str::to_owned);
        next.map_or(Self::Nothing, Self::Cursor)
    }
}

/// Turns as they were read, the newest first, and where older ones go on.
#[derive(Debug)]
pub(super) struct Read {
    pub(super) turns: Vec<Value>,
    pub(super) behind: Behind,
    /// Something was cut from them: fewer at a time are better.
    pub(super) was_cut: bool,
}

fn listed<E>(
    thread: &str,
    from: &Behind,
    limit: usize,
    view: &str,
    ask: &mut Ask<'_, E>,
) -> Result<Value, E> {
    let mut params = json!({ "threadId": thread, "limit": limit, "itemsView": view });
    if let Behind::Cursor(cursor) = from {
        params["cursor"] = json!(cursor);
    }
    ask("thread/turns/list", params)
}

/// Up to `limit` turns from `from` on, with their items.
pub(super) fn turns<E>(
    thread: &str,
    from: &Behind,
    limit: usize,
    ask: &mut Ask<'_, E>,
) -> Result<Read, E> {
    let mut page = listed(thread, from, limit, "full", ask)?;
    if is_cut(&page) && limit > 1 {
        // Turns themselves are missing.
        return turns(thread, from, (limit / 4).max(1), ask);
    }
    let behind = Behind::of(&page);
    let mut turns = taken(&mut page);
    let is_short_of = |turn: &&mut Value| is_cut(turn) || list(turn, "items").iter().any(is_cut);
    let mut was_cut = false;
    for turn in turns.iter_mut().filter(is_short_of) {
        was_cut = true;
        let Some(id) = text(turn, "id").map(str::to_owned) else {
            continue;
        };
        match items(thread, &id, ask) {
            Ok(items) if items.is_empty() => {}
            Ok(items) => take_over(turn, &json!({ "items": items }), "items"),
            // Where they cannot be read by themselves, they are shown as they came.
            Err(_) => break,
        }
    }
    Ok(Read {
        turns,
        behind,
        was_cut,
    })
}

/// Every item of one turn; none of a turn there is not.
pub(super) fn items<E>(thread: &str, turn: &str, ask: &mut Ask<'_, E>) -> Result<Vec<Value>, E> {
    let mut items = Vec::new();
    let mut cursor = Value::Null;
    let mut limit = ITEMS;
    loop {
        let params =
            json!({ "threadId": thread, "turnId": turn, "limit": limit, "cursor": cursor });
        let mut page = ask("thread/items/list", params)?;
        let is_cut_there = |entry: &Value| entry.get("item").is_some_and(is_cut);
        if limit > 1 && (is_cut(&page) || list(&page, "data").iter().any(is_cut_there)) {
            limit = (limit / 4).max(1);
            continue;
        }
        limit = (limit * 2).min(ITEMS);
        let entries = taken(&mut page);
        let next = page.get("nextCursor").cloned().unwrap_or_default();
        let is_over = next.is_null() || next == cursor || entries.is_empty();
        let own = entries.into_iter();
        items.extend(own.filter_map(|mut entry| Some(entry.get_mut("item")?.take())));
        if is_over {
            return Ok(items);
        }
        cursor = next;
    }
}

/// What there is after the newest turn that is known.
#[derive(Debug, Default)]
pub(super) struct Ahead {
    /// The turns after it, or the newest where none of those is known.
    pub(super) turns: HashSet<String>,
    pub(super) known: Option<String>,
    /// Any of them is over.
    pub(super) has_ended: bool,
    /// The newest goes on, and since when it does.
    pub(super) is_running: bool,
    pub(super) running_since: Option<Timestamp>,
}

/// Looks how far the history goes on after the newest turn that `is_known`, without reading what
/// is in it: a turn that goes on may be long by now, and is asked about again and again.
pub(super) fn ahead<E>(
    thread: &str,
    is_known: &dyn Fn(&str) -> bool,
    ask: &mut Ask<'_, E>,
) -> Result<Ahead, E> {
    let page = listed(thread, &Behind::Newest, LOOKED_AT, "notLoaded", ask)?;
    let turns = list(&page, "data");
    // An older one that the server died on reads as if it went on, too.
    let running = turns
        .first()
        .filter(|newest| text(newest, "status") == Some("inProgress"));
    let mut ahead = Ahead::default();
    for (place, turn) in turns.iter().enumerate() {
        let Some(id) = text(turn, "id") else {
            continue;
        };
        if is_known(id) {
            ahead.known = Some(id.to_owned());
            break;
        }
        let goes_on = running.is_some_and(|newest| place == 0 || is_half_of(turn, newest));
        if goes_on {
            ahead.is_running = true;
            ahead.running_since = seconds(turn, "startedAt").or(ahead.running_since);
        }
        ahead.has_ended |= !goes_on;
        ahead.turns.insert(id.to_owned());
    }
    Ok(ahead)
}

/// Which way the history goes on from a turn that was looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    /// With what comes before it.
    Behind,
    /// With the turn right after it, then itself: the two may be one review.
    Around,
}

/// What came of looking for a turn.
#[derive(Debug)]
pub(super) enum Sought {
    /// The turn without its items, and where the history goes on from it.
    There(Value, Behind),
    /// The server has nothing of it, and all that it has is from before.
    Later,
    Nowhere,
}

/// Looks for turn `turn`. Nobody has a cursor for one that was only heard: it is looked for from
/// the newest back, and a page that ends right there then leads on.
pub(super) fn seek<E>(
    thread: &str,
    turn: &str,
    side: Side,
    ask: &mut Ask<'_, E>,
) -> Result<Sought, E> {
    let mut from = Behind::Newest;
    // Where the page before began, and how many turns it had.
    let mut newer: Option<(Behind, usize)> = None;
    while from != Behind::Nothing {
        let page = listed(thread, &from, LISTED, "notLoaded", ask)?;
        let turns = list(&page, "data");
        let place = turns.iter().position(|one| text(one, "id") == Some(turn));
        if let Some(place) = place {
            let found = turns[place].clone();
            let behind = match (side, place, newer) {
                (Side::Behind, place, _) if place + 1 == turns.len() => Behind::of(&page),
                (Side::Behind, place, _) => skip(thread, &from, place + 1, ask)?,
                (Side::Around, 0, Some((from, count))) => skip(thread, &from, count - 1, ask)?,
                (Side::Around, place, _) => skip(thread, &from, place.saturating_sub(1), ask)?,
            };
            return Ok(Sought::There(found, behind));
        }
        let mut ids = turns.iter().filter_map(|one| text(one, "id"));
        if newer.is_none() && !turns.is_empty() && ids.all(|id| is_after(turn, id)) {
            return Ok(Sought::Later);
        }
        let next = Behind::of(&page);
        if next == from || turns.is_empty() {
            break;
        }
        newer = Some((from, turns.len()));
        from = next;
    }
    Ok(Sought::Nowhere)
}

/// Where the history goes on behind the first `count` turns from `from` on.
fn skip<E>(thread: &str, from: &Behind, count: usize, ask: &mut Ask<'_, E>) -> Result<Behind, E> {
    if count == 0 {
        return Ok(from.clone());
    }
    Ok(Behind::of(&listed(thread, from, count, "notLoaded", ask)?))
}

/// Of a conversation the server keeps no index of, as one it had no part in, a page is empty; it
/// makes the index once somebody opens the conversation. Whether it did. Never over the
/// connection that follows the conversation, which would hear no more of it.
pub(super) fn open_up<E>(thread: &str, ask: &mut Ask<'_, E>) -> bool {
    let params = json!({
        "threadId": thread,
        "excludeTurns": true,
        "approvalsReviewer": "user",
    });
    let is_open = ask("thread/resume", params).is_ok();
    if is_open {
        // It sends whoever opened one all that happens in it from then on.
        let _ = ask("thread/unsubscribe", json!({ "threadId": thread }));
    }
    is_open
}

fn taken(page: &mut Value) -> Vec<Value> {
    match page.get_mut("data").map(Value::take) {
        Some(Value::Array(entries)) => entries,
        _ => Vec::new(),
    }
}
