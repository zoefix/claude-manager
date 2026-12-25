//! Filesystem operations that never traverse a reparse point or symbolic link.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, test))]
mod reparse;
mod types;
pub(crate) use types::{Contents, Kind, Meta, TEMP_PREFIX};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::{inspect, last_change, list, place, place_link, read, replace, take};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{inspect, last_change, list, place, place_link, read, replace, take};

pub(crate) fn link_path(target: &[u8]) -> std::io::Result<std::path::PathBuf> {
    #[cfg(unix)]
    {
        Ok(std::path::PathBuf::from(crate::path_text::decode(target)?))
    }
    #[cfg(windows)]
    {
        windows::link_path(target)
    }
}
