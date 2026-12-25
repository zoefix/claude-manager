//! Where a page of the past ends, as its reader passes it back for the one before it. By the ids
//! of a turn and a row alone: they are the same whoever keeps the past, and for as long.

use std::fmt;

/// How the place before a whole turn starts, as Claude's record names a person's message.
const TURN: &str = "u-";

/// The past goes on right before this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PastPlace {
    /// A whole turn, by any of its ids.
    Turn(String),
    /// A row, of the turn it is known to be in.
    Row { turn: Option<String>, row: String },
}

impl PastPlace {
    pub(super) fn parse(place: &str) -> Self {
        if let Some(turn) = place.strip_prefix(TURN) {
            return Self::Turn(turn.to_owned());
        }
        // No row's id has a space in it.
        match place.split_once(' ') {
            Some((turn, row)) => Self::Row {
                turn: Some(turn.to_owned()),
                row: row.to_owned(),
            },
            None => Self::Row {
                turn: None,
                row: place.to_owned(),
            },
        }
    }
}

/// Whether turn `turn` began after turn `other`, as far as their ids say: those the server gives
/// begin with the time.
pub(super) fn is_after(turn: &str, other: &str) -> bool {
    let has_time = |id: &str| id.len() == 36 && id.as_bytes()[14] == b'7';
    has_time(turn) && has_time(other) && turn > other
}

impl fmt::Display for PastPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Turn(turn) => write!(f, "{TURN}{turn}"),
            Self::Row {
                turn: Some(turn),
                row,
            } => write!(f, "{turn} {row}"),
            Self::Row { turn: None, row } => f.write_str(row),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_place_reads_as_it_was_written() {
        let row = |turn: Option<&str>, row: &str| PastPlace::Row {
            turn: turn.map(str::to_owned),
            row: row.to_owned(),
        };
        for (place, written) in [
            (PastPlace::Turn("t1".to_owned()), "u-t1"),
            (row(Some("t1"), "call_1@t1#2"), "t1 call_1@t1#2"),
            (row(None, "call_1@t1"), "call_1@t1"),
        ] {
            assert_eq!(place.to_string(), written);
            assert_eq!(PastPlace::parse(written), place);
        }
    }

    #[test]
    fn a_turn_is_after_another_where_both_ids_tell_when_they_began() {
        let (first, second) = (
            "01a2a5b0-1dad-7f70-a177-de70cc159190",
            "01a2a5b0-4016-7221-96b7-9577f6835ccf",
        );
        assert!(is_after(second, first));
        assert!(!is_after(first, second) && !is_after(first, first));
        for other in ["turn-12", "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b", ""] {
            assert!(!is_after(second, other) && !is_after(other, second));
        }
    }
}
