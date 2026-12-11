//! Claude Manager's desktop shell: the window over the background service, the menu bar
//! extra, and the native pieces a web page can't reach. The daemon owns all state and logic;
//! this program only carries requests, windows, menus, and system integrations.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accessibility;
mod browser_chrome;
mod commands;
mod desktop;
mod diagnostics;
mod dock;
mod editor;
mod error;
mod focus;
#[cfg(any(windows, test))]
mod foreground;
mod lifecycle;
mod link;
mod logging;
mod menu;
mod native;
mod navigation;
mod nofollow;
mod paths;
mod selftest;
mod shell;
mod streams;
#[cfg(windows)]
mod system_menu;
mod system_notice;
#[cfg(test)]
mod test_fixtures;
mod tray;
mod update;
mod voice;
mod window;

use std::process::ExitCode;

fn main() -> ExitCode {
    shell::run()
}
