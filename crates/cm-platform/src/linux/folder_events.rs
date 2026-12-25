//! Watching a folder tree is not supported on Linux: its own notifications name one folder each.
//! Without it the conversation list reads its folders every time, and the git guard reports that
//! it could not watch the folder.

use std::convert::Infallible;
use std::io;
use std::path::Path;
use std::time::Duration;

use crate::linux::unsupported;

pub const MUST_SCAN_SUBDIRS: u32 = 0x0000_0001;
pub const USER_DROPPED: u32 = 0x0000_0002;
pub const KERNEL_DROPPED: u32 = 0x0000_0004;
pub const ROOT_CHANGED: u32 = 0x0000_0020;
pub const ITEM_RENAMED: u32 = 0x0000_0800;
pub const ITEM_IS_DIR: u32 = 0x0002_0000;
pub const ITEM_CLONED: u32 = 0x0040_0000;

/// One event: an absolute path and its `kFSEventStreamEventFlag*` bits.
pub struct RawEvent<'a> {
    pub path: &'a [u8],
    pub flags: u32,
}

pub type Handler = Box<dyn Fn(&[RawEvent<'_>]) + Send + Sync>;

/// A stream that never starts.
pub struct Stream(Infallible);

impl Stream {
    pub fn start(_path: &Path, _latency: Duration, _handler: Handler) -> io::Result<Self> {
        Err(unsupported("watching a folder"))
    }

    pub fn flush(&self) {
        match self.0 {}
    }
}
