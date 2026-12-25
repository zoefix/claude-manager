//! Conversations the daemon runs itself (docs/daemon-chat/stage2.md), with the simulated
//! runtime: a bridge and a Claude Code the test plays (`src/fake_chats/`), driven through
//! the runner as the chat service drives it.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "chat_runner/account_switch.rs"]
mod account_switch;
#[path = "chat/claude_desktop.rs"]
mod claude_desktop;
#[path = "chat_runner/clear.rs"]
mod clear;
#[path = "chat_runner/desktop.rs"]
mod desktop;
#[path = "chat_runner/desktop_served.rs"]
mod desktop_served;
#[path = "chat_runner/engines_served.rs"]
mod engines_served;
#[path = "chat_runner/fork.rs"]
mod fork;
#[path = "chat_runner/in_desktop_served.rs"]
mod in_desktop_served;
#[path = "chat_runner/kept_served.rs"]
mod kept_served;
#[path = "chat_runner/load.rs"]
mod load;
#[path = "chat_runner/memory.rs"]
mod memory;
#[path = "chat_runner/memory_served.rs"]
mod memory_served;
#[path = "chat_runner/notices_served.rs"]
mod notices_served;
#[path = "chat_runner/one_claude_served.rs"]
mod one_claude_served;
#[path = "chat_runner/phone_served.rs"]
mod phone_served;
#[path = "chat_runner/queue.rs"]
mod queue;
#[path = "chat_runner/record_gone_served.rs"]
mod record_gone_served;
#[path = "chat_runner/records_moving_served.rs"]
mod records_moving_served;
#[path = "chat_runner/recovery_load.rs"]
mod recovery_load;
#[path = "chat_runner/recovery_served.rs"]
mod recovery_served;
#[path = "chat_runner/recovery_stopped_served.rs"]
mod recovery_stopped_served;
#[path = "chat_runner/recovery_support.rs"]
mod recovery_support;
#[path = "chat_runner/refused_served.rs"]
mod refused_served;
#[path = "chat_runner/relaunch.rs"]
mod relaunch;
#[path = "chat_runner/screen.rs"]
mod screen;
#[path = "chat_runner/served.rs"]
mod served;
#[path = "chat_runner/start.rs"]
mod start;
#[path = "chat_runner/stop_served.rs"]
mod stop_served;
#[path = "chat_runner/sub_sessions_rules_served.rs"]
mod sub_sessions_rules_served;
#[path = "chat_runner/sub_sessions_served.rs"]
mod sub_sessions_served;
#[path = "chat_runner/sub_sessions_switch_served.rs"]
mod sub_sessions_switch_served;
#[path = "chat_runner/succession_served.rs"]
mod succession_served;
#[path = "chat_runner/support.rs"]
mod support;
#[path = "chat_runner/through.rs"]
mod through;
#[path = "chat_runner/tools_served.rs"]
mod tools_served;
#[path = "chat_runner/trust.rs"]
mod trust;
