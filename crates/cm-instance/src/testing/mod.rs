//! Test doubles for this crate's tests and for the daemon's: a fake
//! `Hypervisor` with an in-process SSH guest, a tiny installed base image, a
//! folder for Linux disks, and a SOCKS5 proxy on 127.0.0.1. Nothing here
//! touches a real VM, the network, or the Mac's own files. Only built with
//! the `test-util` feature.
//!
//! A double that cannot do its job fails loudly, like a test assertion, so
//! `unwrap` is fine here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod disk_location;
mod fake_codex;
mod fake_guest;
mod fake_query_helper;
mod fake_vm;
mod guest_mcp;
mod guest_scripts;
mod held_folders;
mod image;
mod socks;

pub use disk_location::{disk_location, write_location_marker};
pub use fake_codex::{CODEX_VERSION, CodexService, EARLIER_CODEX_VERSION, FakeCodex};
pub use fake_guest::GuestOs;
pub use fake_vm::{Behavior, FAKE_REPORTING_ORDER, FakeHypervisor, FakeVm};
pub use held_folders::HeldFolder;
pub(crate) use held_folders::before_look;
pub use image::{IMAGE_VERSION, fake_image};
pub use socks::{MockSocks, SocksConnect, SocksReply};

/// Three small stand-in `.deb` files in `directory`, with a lock that pins them.
pub use crate::packages::fixture::write as offline_packages;
