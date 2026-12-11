//! A conversation's terminal on a phone (`remote.md`, 第三期契約): the phone sees the screen the
//! computer's terminal pane shows, presses keys by name and pastes whole text. The computer
//! follows the terminal for each opening as it reads it for itself ([`follower`]), keeps a copy
//! of the screen and sends the phone that copy's snapshot and then the output it took
//! ([`copy`], [`backlog`]); it types only fixed bytes for a key and one bracketed paste for a
//! text, each after checking again everything the phone needs for it ([`input`]).
//!
//! A phone given `chatTerminalFit` has the terminal take its size while it uses it
//! ([`fitting`], the host's `chat_host::fit`) and is told whose the size is ([`follower`]).
//!
//! Every opening needs the five switches (to view, send, answer, use full access and use the
//! terminal) at the dispatcher, in the work that types, and in the follower, which ends the
//! opening as soon as any one goes off. Bytes stay in memory: never logged, kept or pushed.

mod backlog;
mod copy;
mod fitting;
mod follower;
mod input;
mod opening;
mod room;
mod serve;

pub(crate) use room::Room;
pub(crate) use serve::{Openings, Ready};
