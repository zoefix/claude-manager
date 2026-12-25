//! The volume an open file or folder is on.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use nix::sys::statvfs::fstatvfs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Volume {
    pub(crate) mount_point: PathBuf,
    /// Its file system, such as `ext4` or `nfs4`.
    pub(crate) file_system: String,
    /// Bytes available to unprivileged users.
    pub(crate) available_bytes: u64,
    pub(crate) is_read_only: bool,
}

/// The volume holding `path`, which is not opened for reading. Errors are the OS error, such as
/// `NotFound`.
pub(crate) fn volume_at(path: &Path) -> io::Result<Volume> {
    let mut options = OpenOptions::new();
    options.read(true).custom_flags(libc::O_PATH);
    volume_of(&options.open(path)?)
}

pub(crate) fn volume_of(file: &File) -> io::Result<Volume> {
    let unknown = || io::Error::other("the system does not say where the volume is mounted");
    let about = fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))?;
    let mount = about
        .lines()
        .find_map(|line| line.strip_prefix("mnt_id:"))
        .ok_or_else(unknown)?;
    let mounts = fs::read_to_string("/proc/self/mountinfo")?;
    let (mount_point, file_system, is_read_only) = mounts
        .lines()
        .find_map(|line| parse(line, mount.trim()))
        .ok_or_else(unknown)?;
    let space = fstatvfs(file)?;
    Ok(Volume {
        mount_point,
        file_system,
        available_bytes: space
            .blocks_available()
            .saturating_mul(space.fragment_size()),
        is_read_only,
    })
}

/// Where the mount numbered `mount` is, its file system, and whether it is read-only, when `line`
/// of `mountinfo` is about it.
fn parse(line: &str, mount: &str) -> Option<(PathBuf, String, bool)> {
    // Optional fields end with a lone hyphen.
    let (about, source) = line.split_once(" - ")?;
    let about: Vec<&str> = about.split(' ').collect();
    let source: Vec<&str> = source.split(' ').collect();
    if *about.first()? != mount {
        return None;
    }
    let is_read_only = |options: &str| options.split(',').any(|option| option == "ro");
    Some((
        unescaped(about.get(4)?),
        (*source.first()?).to_owned(),
        is_read_only(about.get(5)?) || source.get(2).copied().is_some_and(is_read_only),
    ))
}

/// Spaces, tabs, line breaks and backslashes are written as `\` and three octal digits.
fn unescaped(text: &str) -> PathBuf {
    let bytes = text.as_bytes();
    let mut path = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let code = bytes
            .get(at + 1..at + 4)
            .filter(|_| byte == b'\\')
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
        path.push(code.unwrap_or(byte));
        at += if code.is_some() { 4 } else { 1 };
    }
    PathBuf::from(std::ffi::OsString::from_vec(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_names_the_mount_its_kind_and_whether_it_can_be_written() {
        let line = r"36 35 98:0 /mnt1 /mnt/my\040disk rw,noatime master:1 - ext4 /dev/root rw";
        let path = PathBuf::from("/mnt/my disk");
        assert_eq!(parse(line, "36"), Some((path, "ext4".to_owned(), false)));
        assert_eq!(parse(line, "35"), None);
        for line in [
            "36 35 98:0 / /mnt ro,noatime - ext4 /dev/root rw",
            "36 35 98:0 / /mnt rw - ext4 /dev/root ro,errors=continue",
        ] {
            assert!(parse(line, "36").unwrap().2, "{line}");
        }
    }

    #[test]
    fn a_folder_and_what_is_open_there_are_on_one_volume() {
        let dir = tempfile::TempDir::new().unwrap();
        let volume = volume_at(dir.path()).unwrap();
        let folder = fs::canonicalize(dir.path()).unwrap();
        assert!(folder.starts_with(&volume.mount_point), "{volume:?}");
        assert!(
            volume.available_bytes > 0 && !volume.is_read_only,
            "{volume:?}"
        );
        let opened = volume_of(&File::open(dir.path()).unwrap()).unwrap();
        assert_eq!(opened.mount_point, volume.mount_point);
        assert_eq!(opened.file_system, volume.file_system);
    }
}
