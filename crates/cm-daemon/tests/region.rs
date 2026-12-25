//! Accounts whose time zone and language follow where their proxy exits, with the simulated
//! runtime (`docs/proxies.md`〈時區與語言跟隨代理〉). The proxies are SOCKS5 servers on 127.0.0.1
//! that answer for Claude's site and the address and location services themselves; nothing
//! leaves the Mac.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "region/choices.rs"]
mod choices;
#[path = "region/claude.rs"]
mod claude;
#[path = "region/earlier_accounts.rs"]
mod earlier_accounts;
#[path = "region/exits.rs"]
mod exits;
#[path = "region/linux.rs"]
mod linux;
#[path = "region/running.rs"]
mod running;
#[path = "region/starting.rs"]
mod starting;
#[path = "region/support.rs"]
mod support;
#[path = "region/switch.rs"]
mod switch;
#[path = "region/without_claude.rs"]
mod without_claude;
