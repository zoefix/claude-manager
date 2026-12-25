//! What a subagent did that nobody here heard, read from its own official thread once somebody
//! opens it: one of an old page, or of a conversation taken up after it was over.

use cm_chat_proto::desktop::DesktopTask;
use serde_json::Value;

use super::official::{self, Ask, Behind};
use super::reader::Past;
use super::settled;
use crate::codex::subagents::{self, Of};

/// Turns of a subagent read at a time, and in all: few ever have more than one.
const TURNS: usize = 5;
const MAX_TURNS: usize = 20;

impl Past {
    /// What the subagent did that item `item` started, as the desktop's panel shows a task; none
    /// where the item started none, and none of a conversation as it was kept, which has nothing
    /// of its subagents.
    pub fn subagent<E>(
        &mut self,
        item: &str,
        ask: &mut Ask<'_, E>,
    ) -> Result<Option<DesktopTask>, E> {
        let Some((turn, item)) = self.official_item(item, ask)? else {
            return Ok(None);
        };
        let Some(thread) = subagents::thread_in(&item) else {
            return Ok(None);
        };
        let turns = turns_of(thread, ask)?;
        let of = Of {
            agent: None,
            turn: &turn,
        };
        Ok(subagents::read(of, &item, &settled(&turns)))
    }
}

/// The turns of the subagent `thread`, the oldest first.
fn turns_of<E>(thread: &str, ask: &mut Ask<'_, E>) -> Result<Vec<Value>, E> {
    let mut turns = Vec::new();
    let mut from = Behind::Newest;
    while turns.len() < MAX_TURNS && from != Behind::Nothing {
        let mut read = official::turns(thread, &from, TURNS, ask)?;
        let is_unknown = from == Behind::Newest && read.turns.is_empty();
        if is_unknown && official::open_up(thread, ask) {
            read = official::turns(thread, &from, TURNS, ask)?;
        }
        let is_all = read.turns.is_empty() || read.behind == from;
        turns.append(&mut read.turns);
        if is_all {
            break;
        }
        from = read.behind;
    }
    turns.reverse();
    Ok(turns)
}
