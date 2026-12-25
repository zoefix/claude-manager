//! The relay cuts the long texts of an answer that is too long for one line. A page of the
//! history that came that way is read again, fewer turns at a time, until every turn of it is as
//! whole as it can come.

use std::collections::BTreeSet;

use serde_json::Value;

use super::CodexConversation;
use super::lines::Ask;
use super::rows::is_unsettled;
use crate::codex::rows::{Row, is_row_of, row_id};
use crate::codex::wire::{is_cut, list, millis, text};

/// Answers at most for one page.
const MAX_ANSWERS: u8 = 60;
/// The server keeps 64 KiB of a command's output: one of about that many bytes may have been longer.
const LONG_OUTPUT: usize = 65_000;

/// A page on its way to being whole.
#[derive(Debug)]
pub(super) struct Mending {
    pub(super) page: Value,
    /// The turns of it something was cut from.
    left: BTreeSet<String>,
    /// How many turns are asked for at a time, and from where on.
    limit: usize,
    cursor: Option<String>,
    answers: u8,
}

fn cut_turns(page: &Value) -> BTreeSet<String> {
    list(page, "data")
        .iter()
        .filter(|turn| is_cut(turn) || list(turn, "items").iter().any(is_cut))
        .filter_map(|turn| text(turn, "id"))
        .map(str::to_owned)
        .collect()
}

impl Mending {
    /// Puts the turns of `again` in the place of those that were cut.
    fn take_in(&mut self, again: &Value) {
        let Some(Value::Array(turns)) = self.page.get_mut("data") else {
            return;
        };
        for whole in list(again, "data") {
            let id = text(whole, "id").unwrap_or_default();
            let Some(turn) = turns.iter_mut().find(|turn| text(turn, "id") == Some(id)) else {
                continue;
            };
            self.left.remove(id);
            if text(turn, "status") == Some("inProgress") {
                mend_items(turn, whole);
            } else {
                turn.clone_from(whole);
            }
        }
    }
}

/// Only the answer that took the conversation up has what is being said in a turn that runs: just
/// what is over in it comes from the later one.
fn mend_items(turn: &mut Value, whole: &Value) {
    let Some(Value::Array(items)) = turn.get_mut("items") else {
        return;
    };
    for item in items.iter_mut().filter(|item| is_cut(item)) {
        let better = list(whole, "items")
            .iter()
            .find(|one| one.get("id") == item.get("id") && millis(one, "completedAtMs").is_some());
        if let Some(better) = better {
            item.clone_from(better);
        }
    }
}

impl CodexConversation {
    /// Whether `page`, which begins at `cursor`, is read again, as something was cut from it.
    pub(super) fn mends(&mut self, page: &Value, cursor: Option<String>) -> bool {
        let left = cut_turns(page);
        let turns = list(page, "data").len();
        if left.is_empty() || turns < 2 {
            return false;
        }
        self.reading.get_or_insert_default().mending = Some(Mending {
            page: page.clone(),
            left,
            limit: turns / 2,
            cursor,
            answers: 0,
        });
        self.go_on_mending();
        true
    }

    fn go_on_mending(&mut self) {
        let mending = self.reading.as_ref().and_then(|read| read.mending.as_ref());
        if let Some((limit, cursor)) = mending.map(|one| (one.limit, one.cursor.clone())) {
            self.ask_turns(limit, cursor.as_deref(), Ask::Mend);
        }
    }

    pub(super) fn on_read_again(&mut self, outcome: Result<&Value, &Value>) {
        let mending = self.reading.as_mut().and_then(|read| read.mending.take());
        let Some(mut mending) = mending else { return };
        mending.answers += 1;
        let is_unfinished = match outcome {
            Err(_) => false,
            Ok(again) if mending.limit > 1 && !cut_turns(again).is_empty() => {
                mending.limit /= 2;
                true
            }
            Ok(again) => {
                mending.take_in(again);
                mending.cursor = text(again, "nextCursor").map(str::to_owned);
                !mending.left.is_empty() && mending.cursor.is_some()
            }
        };
        if is_unfinished && mending.answers < MAX_ANSWERS {
            self.reading.get_or_insert_default().mending = Some(mending);
            self.go_on_mending();
        } else {
            self.on_whole_page(&mending.page);
        }
    }

    /// What was heard whole stays so when the history has only a part of it.
    pub(super) fn keep_whole(&self, turn: &str, item: &Value, rows: &mut Vec<Row>) {
        let output = text(item, "aggregatedOutput").unwrap_or_default();
        if !is_cut(item) && output.len() < LONG_OUTPUT {
            return;
        }
        let first = row_id(text(item, "id").unwrap_or_default(), turn);
        rows.retain(|row| {
            let known = self.items.get(&row.id);
            !is_row_of(&row.id, &first) || known.is_none_or(|known| is_unsettled(&known.item.body))
        });
    }
}
