//! Turns and commands that are over, remembered for a while. The server may name one again: a
//! command of such a turn goes on by itself, a history or a list from before a command's end
//! still has it as running, and how one ended that was only missed may yet be told.

use std::collections::VecDeque;

use cm_chat_proto::Timestamp;

const KEPT_TURNS: usize = 50;
const KEPT_COMMANDS: usize = 200;
/// Room for what a command holds beside its texts.
const RECORD_ROOM: usize = 64;

/// A command that is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Gone {
    /// Empty where nobody told it.
    pub(super) turn: String,
    pub(super) item: String,
    /// As the server named it with the end.
    pub(super) process: Option<String>,
    pub(super) started_at: Option<Timestamp>,
    /// The id it went by here, where the server did not tell the end itself: it was only missing
    /// among those that run.
    pub(super) missed: Option<String>,
}

impl Gone {
    fn is(&self, turn: &str, item: &str) -> bool {
        self.item == item && (self.turn == turn || self.turn.is_empty())
    }

    fn bytes(&self) -> usize {
        let length = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        let names = self.turn.len() + self.item.len();
        RECORD_ROOM + names + length(&self.process) + length(&self.missed)
    }
}

/// The newest last.
#[derive(Debug, Clone, Default)]
pub(super) struct Over {
    turns: VecDeque<String>,
    commands: VecDeque<Gone>,
}

impl Over {
    pub(super) fn note_turn(&mut self, turn: &str) {
        self.turns.retain(|known| known != turn);
        self.turns.push_back(turn.to_owned());
        if self.turns.len() > KEPT_TURNS {
            self.turns.pop_front();
        }
    }

    pub(super) fn has_turn(&self, turn: &str) -> bool {
        self.turns.iter().any(|known| known == turn)
    }

    /// `gone` is over; what was known of that before.
    pub(super) fn note(&mut self, gone: Gone) -> Option<Gone> {
        let known = self
            .commands
            .iter()
            .position(|known| known.is(&gone.turn, &gone.item));
        let before = known.and_then(|at| self.commands.remove(at));
        self.commands.push_back(gone);
        if self.commands.len() > KEPT_COMMANDS {
            // The end of one that was missed is still to be told.
            let told = self.commands.iter().position(|gone| gone.missed.is_none());
            self.commands.remove(told.unwrap_or_default());
        }
        before
    }

    /// Whether the command begun at `started_at` is over; one begun later under its id is not.
    pub(super) fn has_run(&self, turn: &str, item: &str, started_at: Option<Timestamp>) -> bool {
        self.commands
            .iter()
            .any(|gone| gone.is(turn, item) && started_at <= gone.started_at)
    }

    /// Whether the server told the end of `process`.
    pub(super) fn has_process(&self, item: &str, process: Option<&str>) -> bool {
        let is_it = |gone: &Gone| gone.item == item && gone.process.as_deref() == process;
        process.is_some() && self.commands.iter().any(is_it)
    }

    /// What it takes in memory, about.
    pub(super) fn bytes(&self) -> usize {
        let turns: usize = self.turns.iter().map(String::len).sum();
        turns + self.commands.iter().map(Gone::bytes).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn at(ms: i64) -> Option<Timestamp> {
        Timestamp::from_millisecond(ms).ok()
    }

    fn told(turn: &str, item: &str) -> Gone {
        Gone {
            turn: turn.to_owned(),
            item: item.to_owned(),
            process: Some("7106".to_owned()),
            started_at: at(1000),
            missed: None,
        }
    }

    fn missed(turn: &str, item: &str) -> Gone {
        Gone {
            process: None,
            missed: Some(format!("{item}@{turn}")),
            ..told(turn, item)
        }
    }

    #[test]
    fn remembers_the_newest_turns_each_once() {
        let mut over = Over::default();
        over.note_turn("first");
        for index in 1..KEPT_TURNS {
            over.note_turn(&format!("turn-{index}"));
        }
        over.note_turn("first");
        assert_eq!(over.turns.len(), KEPT_TURNS);
        assert!(over.has_turn("turn-1"));
        over.note_turn("last");
        assert_eq!(over.turns.len(), KEPT_TURNS);
        assert!(over.has_turn("first") && over.has_turn("last"));
        assert!(!over.has_turn("turn-1"), "the oldest gives way");
    }

    #[test]
    fn tells_a_run_that_is_over_from_a_later_one() {
        let mut over = Over::default();
        over.note(told("turn-1", "c1"));
        assert!(over.has_run("turn-1", "c1", at(1000)));
        assert!(over.has_run("turn-1", "c1", None));
        assert!(!over.has_run("turn-1", "c1", at(1001)), "begun again");
        assert!(!over.has_run("turn-2", "c1", at(1000)), "of another turn");
        over.note(missed("", "c2"));
        assert!(over.has_run("turn-1", "c2", at(900)), "its turn unknown");
    }

    #[test]
    fn knows_a_process_by_the_end_the_server_told() {
        let mut over = Over::default();
        over.note(told("turn-1", "c1"));
        over.note(missed("turn-1", "c2"));
        assert!(over.has_process("c1", Some("7106")));
        assert!(!over.has_process("c1", Some("40040")));
        assert!(!over.has_process("c2", Some("7106")));
        assert!(!over.has_process("c2", None));
    }

    #[test]
    fn gives_back_what_was_known_of_the_same_command() {
        let mut over = Over::default();
        assert_eq!(over.note(missed("turn-1", "c1")), None);
        assert_eq!(over.note(told("turn-2", "c1")), None);
        assert_eq!(
            over.note(told("turn-1", "c1")),
            Some(missed("turn-1", "c1"))
        );
        assert_eq!(over.note(told("turn-1", "c1")), Some(told("turn-1", "c1")));
        // One whose turn nobody told is found by its id alone.
        assert_eq!(over.note(missed("", "c2")), None);
        assert_eq!(over.note(told("turn-1", "c2")), Some(missed("", "c2")));
        assert_eq!(over.commands.len(), 3);
    }

    #[test]
    fn lets_go_of_the_oldest_but_of_those_missed_last() {
        let mut over = Over::default();
        over.note(missed("turn-1", "missed"));
        for index in 0..KEPT_COMMANDS * 2 {
            over.note(told("turn-1", &format!("c{index}")));
        }
        assert_eq!(over.commands.len(), KEPT_COMMANDS);
        assert!(over.has_run("turn-1", "missed", None));
        assert!(over.has_run("turn-1", "c399", None));
        assert!(!over.has_run("turn-1", "c0", None));
        for index in 0..KEPT_COMMANDS * 2 {
            over.note(missed("turn-2", &format!("c{index}")));
        }
        assert_eq!(over.commands.len(), KEPT_COMMANDS);
        assert!(over.bytes() < KEPT_COMMANDS * 200);
    }
}
