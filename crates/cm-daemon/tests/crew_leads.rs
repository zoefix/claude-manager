//! The goals' 駕駛員 conversations (`docs/crew.md`〈駕駛員對話〉) on scripted runners in place of the
//! accounts' Claude Code, over a stand-in for the crew's core: a goal starts on the first lead
//! that can take it, a usage limit moves the same session to the next lead (or a new
//! conversation from a brief when sync is off), nobody left means waiting and saying why, the
//! goals' conversations stay out of every account's lists, news goes in at once and wakes an
//! idle goal, a pause holds both, a switch is planned ahead with the lead's handover note, a
//! conversation without a record gives way to a new one, and a daemon that starts again goes on
//! from there.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod crew_chat;

#[path = "crew_leads/again.rs"]
mod again;
#[path = "crew_leads/at_once.rs"]
mod at_once;
#[path = "crew_leads/broke_off.rs"]
mod broke_off;
#[path = "crew_leads/code_mode.rs"]
mod code_mode;
#[path = "crew_leads/compacted.rs"]
mod compacted;
#[path = "crew_leads/endings.rs"]
mod endings;
#[path = "crew_leads/first.rs"]
mod first;
#[path = "crew_leads/handover.rs"]
mod handover;
#[path = "crew_leads/held.rs"]
mod held;
#[path = "crew_leads/hidden.rs"]
mod hidden;
#[path = "crew_leads/late_tools.rs"]
mod late_tools;
#[path = "crew_leads/memory.rs"]
mod memory;
#[path = "crew_leads/menu.rs"]
mod menu;
#[path = "crew_leads/missing.rs"]
mod missing;
#[path = "crew_leads/news.rs"]
mod news;
#[path = "crew_leads/pause.rs"]
mod pause;
#[path = "crew_leads/pictures.rs"]
mod pictures;
#[path = "crew_leads/planned.rs"]
mod planned;
#[path = "crew_leads/record.rs"]
mod record;
#[path = "crew_leads/restart.rs"]
mod restart;
#[path = "crew_leads/sub_sessions.rs"]
mod sub_sessions;
#[path = "crew_leads/support.rs"]
mod support;
#[path = "crew_leads/waiting.rs"]
mod waiting;
