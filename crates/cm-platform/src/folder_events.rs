//! Changes in a folder tree as the system reports them, for watchers that act on them (the git
//! guard, the conversation list): one stream per folder, FSEvents with file-level events on
//! macOS and a recursive `ReadDirectoryChangesW` on Windows; on Linux none ever starts. Each
//! event is a path and `kFSEventStreamEventFlag*` bits; on Windows lost or unreadable
//! notifications and a moved or replaced root arrive as the same drop and root bits, with an
//! empty path.

#[cfg(any(windows, test))]
mod notifications;
#[cfg(target_os = "macos")]
#[path = "folder_events/fsevents.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "linux/folder_events.rs"]
mod platform;
#[cfg(windows)]
#[path = "folder_events/windows.rs"]
mod platform;

pub use platform::{
    Handler, ITEM_CLONED, ITEM_IS_DIR, ITEM_RENAMED, KERNEL_DROPPED, MUST_SCAN_SUBDIRS,
    ROOT_CHANGED, RawEvent, Stream, USER_DROPPED,
};
