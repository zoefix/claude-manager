//! What the computer tells a phone of a terminal it opened: the answer to `chatTerminal.open`,
//! and the events of its stream. The phone feeds them into its own `cm_chat_screen::Screen`
//! and draws that.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::channel::SubscriptionId;
use crate::redact::Length;

/// What the computer opened for `chatTerminal.open`, for the dispatcher to number its stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOpening {
    /// The computer's id of this opening, a key of the chat contract's: the phone names it in
    /// every other request about it.
    pub terminal: String,
    /// Which `claude` of the conversation's runs in it: a new one starts when the computer takes
    /// the conversation up again in another mode. Each `screen` names its own.
    pub generation: u64,
    pub cols: u16,
    pub rows: u16,
    /// The computer's own terminal pane of the conversation is open.
    #[serde(default)]
    pub is_desktop_watching: bool,
}

/// The answer to `chatTerminal.open`: the terminal, and the subscription whose events follow
/// from `sequence`, a `screen` first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOpened {
    pub subscription: u64,
    pub sequence: u64,
    pub terminal: String,
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub cols: u16,
    #[serde(default)]
    pub rows: u16,
    #[serde(default)]
    pub is_desktop_watching: bool,
}

impl TerminalOpened {
    pub fn of(opening: TerminalOpening, subscription: SubscriptionId, sequence: u64) -> Self {
        let TerminalOpening {
            terminal,
            generation,
            cols,
            rows,
            is_desktop_watching,
        } = opening;
        Self {
            subscription: subscription.0,
            sequence,
            terminal,
            generation,
            cols,
            rows,
            is_desktop_watching,
        }
    }

    pub fn subscription_id(&self) -> SubscriptionId {
        SubscriptionId(self.subscription)
    }
}

/// One event of a terminal's stream. Each is numbered as any stream's; on a gap the phone asks
/// for `chatTerminal.resync`. Bytes are what the program wrote, base64 in `data`: never kept,
/// logged or put in a notification. `Debug` shows their length alone.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TerminalEvent {
    /// Part `part` (from 1) of `parts` of bytes that draw the screen into a fresh terminal of
    /// `cols` by `rows`, scrollback first (`Screen::snapshot_within`). On the first part the
    /// phone starts a new screen of that size; it shows it once every part is in, in order.
    /// Each part's bytes are at most
    /// [`TERMINAL_PART_BYTES`](crate::api::limits::TERMINAL_PART_BYTES). It comes first, after a
    /// `resync`, after a `relaunching`, and whenever the computer dropped output the phone was
    /// too slow for.
    Screen {
        generation: u64,
        cols: u16,
        rows: u16,
        part: u32,
        parts: u32,
        data: String,
    },
    /// The program's output after the screen, as it came: `at` is where its first byte stands
    /// in this generation's output, so the phone sees a piece it missed.
    Output {
        generation: u64,
        at: u64,
        data: String,
    },
    /// The computer's pane of the terminal was made this size; it comes between outputs, in
    /// order. A phone never resizes a terminal.
    Resize {
        generation: u64,
        cols: u16,
        rows: u16,
    },
    /// The computer is starting the conversation's `claude` again; a `screen` of the next
    /// generation follows.
    Relaunching,
    /// Whether the computer's own terminal pane of the conversation is open.
    Desktop { is_watching: bool },
    /// Whose size the terminal has, to a phone given
    /// [`PhoneFeature::ChatTerminalFit`](crate::api::PhoneFeature::ChatTerminalFit): right after
    /// the first `screen`, and whenever it changes. The size itself comes as `resize`.
    Owner {
        #[serde(default, deserialize_with = "crate::api::lenient::or_unknown")]
        owner: TerminalOwner,
    },
    /// The opening is over; the stream says nothing more.
    Ended {
        #[serde(default, deserialize_with = "crate::api::lenient::or_unknown")]
        reason: TerminalEndReason,
    },
    /// One a newer computer added.
    #[default]
    #[serde(other)]
    Unknown,
}

impl TerminalEvent {
    pub fn is_ended(&self) -> bool {
        matches!(self, Self::Ended { .. })
    }
}

impl fmt::Debug for TerminalEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Screen {
                generation,
                cols,
                rows,
                part,
                parts,
                data,
            } => formatter
                .debug_struct("Screen")
                .field("generation", generation)
                .field("cols", cols)
                .field("rows", rows)
                .field("part", part)
                .field("parts", parts)
                .field("data", &Length(data.len()))
                .finish(),
            Self::Output {
                generation,
                at,
                data,
            } => formatter
                .debug_struct("Output")
                .field("generation", generation)
                .field("at", at)
                .field("data", &Length(data.len()))
                .finish(),
            Self::Resize {
                generation,
                cols,
                rows,
            } => formatter
                .debug_struct("Resize")
                .field("generation", generation)
                .field("cols", cols)
                .field("rows", rows)
                .finish(),
            Self::Relaunching => formatter.write_str("Relaunching"),
            Self::Desktop { is_watching } => formatter
                .debug_struct("Desktop")
                .field("is_watching", is_watching)
                .finish(),
            Self::Owner { owner } => formatter
                .debug_struct("Owner")
                .field("owner", owner)
                .finish(),
            Self::Ended { reason } => formatter
                .debug_struct("Ended")
                .field("reason", reason)
                .finish(),
            Self::Unknown => formatter.write_str("Unknown"),
        }
    }
}

/// Who the terminal's size is for, as one phone is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TerminalOwner {
    /// This phone: the terminal has its size.
    #[serde(rename = "self")]
    ThisPhone,
    /// The computer's terminal pane.
    #[serde(rename = "desktop")]
    Desktop,
    /// Another phone, the last to take it.
    #[serde(rename = "otherPhone")]
    OtherPhone,
    /// Nobody: the size stays as it was last.
    #[serde(rename = "none")]
    Nobody,
    #[default]
    #[serde(other, rename = "unknown")]
    Unknown,
}

/// Why an opening of a terminal ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalEndReason {
    /// The conversation's `claude` ended.
    Exited,
    /// The account stopped.
    AccountStopped,
    /// The conversation no longer runs where the computer could reach its terminal.
    HostGone,
    /// The person at the computer turned this phone's terminal off, or a switch it needs, or
    /// removed the phone.
    SwitchOff,
    /// It was open for [`TERMINAL_OPEN_LIMIT`](crate::api::limits::TERMINAL_OPEN_LIMIT).
    TimeUp,
    /// The computer is going to sleep.
    ComputerAsleep,
    /// The person at the computer sent this phone away from the terminal; it may open it again.
    ClosedOnComputer,
    #[default]
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn events_read_as_the_contract_spells_them() {
        let output = TerminalEvent::Output {
            generation: 2,
            at: 4096,
            data: "aGk=".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&output).unwrap(),
            json!({ "kind": "output", "generation": 2, "at": 4096, "data": "aGk=" })
        );
        let ended: TerminalEvent =
            serde_json::from_value(json!({ "kind": "ended", "reason": "teleported" })).unwrap();
        assert_eq!(
            ended,
            TerminalEvent::Ended {
                reason: TerminalEndReason::Unknown
            }
        );
        let newer: TerminalEvent = serde_json::from_value(json!({ "kind": "bell" })).unwrap();
        assert_eq!(newer, TerminalEvent::Unknown);
        let closed: TerminalEvent =
            serde_json::from_value(json!({ "kind": "ended", "reason": "closedOnComputer" }))
                .unwrap();
        assert_eq!(
            closed,
            TerminalEvent::Ended {
                reason: TerminalEndReason::ClosedOnComputer
            }
        );
    }

    #[test]
    fn the_owner_reads_as_the_contract_spells_it() {
        for (owner, word) in [
            (TerminalOwner::ThisPhone, "self"),
            (TerminalOwner::Desktop, "desktop"),
            (TerminalOwner::OtherPhone, "otherPhone"),
            (TerminalOwner::Nobody, "none"),
        ] {
            let event = TerminalEvent::Owner { owner };
            let wire = json!({ "kind": "owner", "owner": word });
            assert_eq!(serde_json::to_value(&event).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<TerminalEvent>(wire).unwrap(),
                event
            );
        }
        let newer: TerminalEvent =
            serde_json::from_value(json!({ "kind": "owner", "owner": "watch" })).unwrap();
        assert_eq!(
            newer,
            TerminalEvent::Owner {
                owner: TerminalOwner::Unknown
            }
        );
    }

    #[test]
    fn debug_shows_no_bytes() {
        let screen = TerminalEvent::Screen {
            generation: 1,
            cols: 80,
            rows: 24,
            part: 1,
            parts: 1,
            data: "c2VjcmV0".to_owned(),
        };
        assert!(!format!("{screen:?}").contains("c2VjcmV0"));
    }
}
