//! A paired phone on the daemon's own conversations, the whole way (docs/daemon-chat/remote.md):
//! a phone made of `cm_remote`'s phone side, through the relay socket of a local front of the
//! fake account server, the remote methods, the chat service and the daemon's runners, with a
//! bridge and a Claude Code the test plays (`src/fake_chats/`). Notifications reach the
//! front, which keeps them; the computer's keyboard and mouse are the simulated runtime's.
//! Nothing leaves this computer; secrets stay in memory.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "remote_chats/accounts.rs"]
mod accounts;
#[path = "remote_chats/answers.rs"]
mod answers;
#[path = "chat/claude_desktop.rs"]
mod claude_desktop;
#[path = "remote_chats/closing.rs"]
mod closing;
#[path = "remote_chats/codex_beside.rs"]
mod codex_beside;
#[path = "remote_chats/codex_branches.rs"]
mod codex_branches;
#[path = "remote_chats/computer.rs"]
mod computer;
#[path = "remote_chats/disks.rs"]
mod disks;
#[path = "remote_chats/doing.rs"]
mod doing;
#[path = "remote_chats/engines.rs"]
mod engines;
#[path = "remote_chats/flow.rs"]
mod flow;
#[allow(dead_code)]
#[path = "remote/front.rs"]
mod front;
#[path = "remote_chats/in_desktop.rs"]
mod in_desktop;
#[path = "remote_chats/joined.rs"]
mod joined;
#[path = "remote_chats/kept.rs"]
mod kept;
#[allow(dead_code)]
#[path = "remote/link.rs"]
mod link;
#[path = "remote_chats/links.rs"]
mod links;
#[path = "remote_chats/list.rs"]
mod list;
#[path = "remote_chats/list_cost.rs"]
mod list_cost;
#[path = "remote_chats/live_activity.rs"]
mod live_activity;
#[path = "remote_chats/load.rs"]
mod load;
#[path = "remote_chats/models.rs"]
mod models;
#[path = "remote_chats/not_started.rs"]
mod not_started;
#[path = "remote_chats/overview.rs"]
mod overview;
#[path = "remote_chats/past.rs"]
mod past;
#[allow(dead_code)]
#[path = "remote/phone.rs"]
mod phone;
#[path = "remote_chats/real_linux.rs"]
mod real_linux;
#[path = "remote_chats/real_plugin.rs"]
mod real_plugin;
#[path = "remote_chats/real_timeout.rs"]
mod real_timeout;
#[path = "remote_chats/rebuilt.rs"]
mod rebuilt;
#[allow(dead_code)]
#[path = "chat_runner/recovery_support.rs"]
mod recovery_support;
#[path = "remote_chats/resumed.rs"]
mod resumed;
#[path = "remote_chats/rewound.rs"]
mod rewound;
#[path = "remote_chats/see.rs"]
mod see;
#[allow(dead_code)]
#[path = "chat_runner/served.rs"]
mod served;
#[path = "remote_chats/settings.rs"]
mod settings;
#[path = "remote_chats/setup.rs"]
mod setup;
#[path = "remote_chats/shown.rs"]
mod shown;
#[path = "remote_chats/sub_sessions.rs"]
mod sub_sessions;
#[allow(dead_code)]
#[path = "chat_runner/support.rs"]
mod support;
#[path = "remote_chats/terminal.rs"]
mod terminal;
#[path = "remote_chats/terminal_fit.rs"]
mod terminal_fit;
#[path = "remote_chats/together.rs"]
mod together;
