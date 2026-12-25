//! What the official server kept of a conversation, as items: the same translation the running
//! conversation goes through, so that both show the same.

mod chosen;
mod in_passing;
mod official;
mod place;
mod plans;
mod reader;
mod shown;
mod stretch;
mod subagent;
#[cfg(test)]
mod tests;
mod whole;

use std::borrow::Cow;

use cm_chat_proto::{ChatItem, FileChange, ItemBody, ToolState};
use serde_json::{Value, json};

use super::ending::{Heard, end_rows};
use super::in_passing::Asked;
use super::notices::is_mark;
use super::rows::{Place, Row, group_for, rows_of};
use super::wire::text;
use crate::conversation::turn::note_change;

pub use official::Ask;
pub use reader::{Past, PastPage, Since};
pub use shown::ShownTurn;
use shown::shown;
use whole::{Cuts, WholeTurn, whole_turns};

/// One turn of the official history as the rows it shows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PastTurn {
    /// The official turns it is, the one its items come under first: a review's two are one here.
    pub(crate) ids: Vec<String>,
    /// It still ran when the page was read: no end closes it.
    pub(crate) is_running: bool,
    /// It has no end of its own.
    pub(crate) is_broken_off: bool,
    /// The row of the plan it came to, while nothing was said since.
    pub(crate) open_plan: Option<String>,
    /// What it asked in passing, and what became of that.
    pub(crate) asked: Vec<Asked>,
    /// None of one that shows nothing.
    pub(crate) rows: Vec<Row>,
}

/// Official `turns` up to the conversation's newest, oldest first, as they stand: only that one
/// can run, a review as both its halves. While the conversation is at work the server says so of
/// each turn it died on, too.
pub(crate) fn settled(turns: &[Value]) -> Cow<'_, [Value]> {
    all_over_but(turns.last().and_then(root_of), turns)
}

/// `turns` as they stand where none but `newest` can run.
fn all_over_but<'a>(newest: Option<&str>, turns: &'a [Value]) -> Cow<'a, [Value]> {
    let is_dead =
        |turn: &Value| text(turn, "status") == Some("inProgress") && root_of(turn) != newest;
    if !turns.iter().any(is_dead) {
        return Cow::Borrowed(turns);
    }
    let mut turns = turns.to_vec();
    for turn in turns.iter_mut().filter(|turn| is_dead(turn)) {
        turn["status"] = json!("interrupted");
    }
    Cow::Owned(turns)
}

fn root_of(turn: &Value) -> Option<&str> {
    text(turn, "rootTurnId").or_else(|| text(turn, "id"))
}

/// Official `turns` up to the conversation's newest, oldest first, each with its rows, calls in
/// a row grouped.
pub(crate) fn turns_of(turns: &[Value]) -> Vec<PastTurn> {
    let cuts = Cuts {
        before_oldest: true,
        behind_newest: false,
    };
    whole_turns(turns, cuts).iter().map(past_turn).collect()
}

/// The items of any run of official `turns`, oldest first, as `thread/turns/list` or
/// `initialTurnsPage` gives them with their items whole. `order` counts from 0 within them.
pub fn items(turns: &[Value]) -> Vec<ChatItem> {
    let turns = settled(turns);
    let cuts = Cuts {
        before_oldest: true,
        behind_newest: true,
    };
    let whole = whole_turns(&turns, cuts);
    let shown = shown(whole.iter().map(past_turn));
    let items = shown.into_iter().flat_map(|turn| turn.items);
    let mut items: Vec<ChatItem> = items.collect();
    for (item, order) in items.iter_mut().zip(0..) {
        item.order = order;
    }
    items
}

/// Official `turns`, oldest first, as viewers get them. No review is cut in two at either end,
/// and `has_newest` says whether the last of them is the conversation's newest.
fn shown_turns(turns: &[Value], has_newest: bool) -> Vec<ShownTurn> {
    let newest = turns.last().filter(|_| has_newest).and_then(root_of);
    let turns = all_over_but(newest, turns);
    shown(whole_turns(&turns, Cuts::NONE).iter().map(past_turn))
}

fn past_turn(turn: &WholeTurn<'_>) -> PastTurn {
    let is_running = turn.is_running();
    let mut rows = rows_in(turn);
    if let Some(plan) = &turn.plan {
        plan.show(&mut rows);
    }
    for asked in &turn.asked {
        asked.show(&mut rows);
    }
    if !is_running && !turn.is_end_elsewhere {
        let end = closing(turn.turn, &rows);
        rows.extend(end);
    }
    let mut at = turn.started_at();
    for row in &mut rows {
        at = row.at.or(at);
        row.at = at;
    }
    PastTurn {
        ids: turn.ids(),
        is_running,
        is_broken_off: turn.is_broken_off(),
        open_plan: turn.plan.as_ref().and_then(|plan| plan.open_row().cloned()),
        asked: turn.asked.clone(),
        rows,
    }
}

/// What the items of a turn show, calls in a row grouped.
fn rows_in(turn: &WholeTurn<'_>) -> Vec<Row> {
    let is_over = !turn.is_running();
    let mut is_opened = false;
    let mut rows: Vec<Row> = Vec::new();
    for placed in turn.items() {
        let is_message = text(placed.item, "type") == Some("userMessage");
        let place = Place {
            turn: turn.id,
            is_opening: is_message && !is_opened,
            is_over,
            is_review: turn.is_review(),
        };
        is_opened |= is_message;
        for mut row in rows_of(placed.item, place) {
            row.at = placed.at.or(row.at);
            // Going back to before a review names the half that holds its message: the server
            // knows no start of the other to fork before.
            if let Some(reference) = &mut row.reference {
                placed.turn.clone_into(reference);
            }
            if let ItemBody::Tool(call) = &mut row.body {
                call.group = group_for(rows.iter().rev().map(|before| &before.body), &call.call);
            }
            rows.push(row);
        }
    }
    rows
}

/// What closes a turn that is over. One that showed nothing gets no end, which viewers draw as
/// an empty reply, but keeps the notice of what went wrong: a compaction that failed or was
/// stopped leaves nothing else, and one that got through only its mark.
fn closing(turn: &Value, rows: &[Row]) -> Vec<Row> {
    let mut end = end_rows(turn, changed_files(rows), &Heard::default());
    if rows.iter().all(|row| is_mark(&row.body)) {
        end.retain(|row| !matches!(row.body, ItemBody::TurnEnd { .. }));
    }
    end
}

/// What the changes of a turn came to, file by file.
fn changed_files(rows: &[Row]) -> Vec<FileChange> {
    let mut files = Vec::new();
    for row in rows {
        if let ItemBody::Tool(call) = &row.body
            && call.state == ToolState::Done
            && matches!(call.name.as_str(), "Write" | "Edit")
            && let Some(change) = &call.file_change
        {
            note_change(&mut files, change.clone());
        }
    }
    files
}
