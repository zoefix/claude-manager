//! 協作 on a phone, the whole way (`docs/crew.md`, `docs/daemon-chat/remote.md`): a paired phone
//! through the relay socket of a local front of the fake account server, the remote methods and
//! the daemon's crew, with a lead and an account member on scripted Claude Code, a member on a
//! Codex that speaks the app-server protocol, and a real git repository in a temporary folder.
//! Whatever the computer sent the phone is looked through for paths, addresses and tokens.
//!
//! Run: `TMPDIR=/private/tmp/rc cargo test -p cm-daemon --features fake --test remote_crew`
//! (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod crew_chat;

#[path = "remote_crew/changes.rs"]
mod changes;
#[allow(dead_code)]
#[path = "crew_whole/codex.rs"]
mod codex;
#[path = "remote_crew/crew2.rs"]
mod crew2;
#[path = "remote_crew/crew3.rs"]
mod crew3;
#[allow(dead_code)]
#[path = "remote/front.rs"]
mod front;
#[path = "remote_crew/goal.rs"]
mod goal;
#[path = "remote_crew/hand_in.rs"]
mod hand_in;
#[allow(dead_code)]
#[path = "remote/link.rs"]
mod link;
#[path = "remote_crew/live.rs"]
mod live;
#[path = "remote_crew/live_activity.rs"]
mod live_activity;
#[path = "remote_crew/notices.rs"]
mod notices;
#[allow(dead_code)]
#[path = "remote/phone.rs"]
mod phone;
#[path = "remote_crew/refusals.rs"]
mod refusals;
#[path = "remote_crew/setup.rs"]
mod setup;
#[allow(dead_code)]
#[path = "crew_whole/support.rs"]
mod support;
