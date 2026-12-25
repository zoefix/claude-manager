//! The guard end to end: real FSEvents on temporary folders, and the real `/usr/bin/git` (the
//! Command Line Tools) where git's behavior matters. A temporary home folder keeps both away
//! from the user's own configuration. macOS only: the guard is told of no changes on Linux.
#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used)]

#[cfg(unix)]
mod across;
#[cfg(unix)]
mod bases;
#[cfg(unix)]
mod bursts;
#[cfg(unix)]
mod config;
#[cfg(unix)]
mod git;
#[cfg(unix)]
mod global;
#[cfg(unix)]
mod global_restart;
#[cfg(unix)]
mod harness;
#[cfg(unix)]
mod hooks;
#[cfg(unix)]
mod links;
#[cfg(unix)]
mod links_above;
#[cfg(unix)]
mod outside;
#[cfg(unix)]
mod outside_moves;
#[cfg(unix)]
mod planting;
#[cfg(unix)]
mod receive;
#[cfg(unix)]
mod sharing;
#[cfg(unix)]
mod through_links;
