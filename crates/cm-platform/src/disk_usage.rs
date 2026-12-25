//! How much space files really take on disk.
//!
//! Sizes are allocated blocks, never the apparent length of sparse files. On APFS a
//! copy-on-write clone can be counted by the blocks it does not share with any other file
//! ([`Count::Private`]); elsewhere that falls back to its allocated blocks.
//!
//! Walks never follow symbolic links (each folder is opened relative to its parent with
//! `O_NOFOLLOW`), stay on the volume they start on, count a hard-linked file once, and stop at
//! a deadline.
#![allow(unsafe_code)]

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::io;
use std::mem;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

/// Folders nested deeper than this are left out (and the result marked incomplete); each
/// level holds one open descriptor.
const MAX_DEPTH: usize = 128;
/// Size of the `getattrlist` reply: length, returned attributes, private size.
#[cfg(target_os = "macos")]
const REPLY_LEN: usize = 4 + mem::size_of::<libc::attribute_set_t>() + 8;

/// What to count for each regular file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    /// Every block allocated to the file, shared or not.
    Allocated,
    /// Only blocks no other file shares (APFS clones); allocated blocks where the volume
    /// cannot tell.
    Private,
}

/// Measures files and folders until a deadline, counting each hard-linked file once across
/// every measurement it makes.
#[derive(Debug)]
pub struct DiskMeter {
    deadline: Instant,
    /// Device and inode of hard-linked files already counted.
    linked: HashSet<(u64, u64)>,
    is_complete: bool,
}

impl DiskMeter {
    pub fn new(time_limit: Duration) -> Self {
        Self {
            deadline: Instant::now() + time_limit,
            linked: HashSet::new(),
            is_complete: true,
        }
    }

    /// Whether everything measured so far was measured in full: nothing was unreadable and
    /// time did not run out.
    pub fn is_complete(&self) -> bool {
        self.is_complete
    }

    /// The bytes `path` takes, with everything inside it when it is a folder. A symbolic link
    /// counts as itself; folders of other volumes (mount points) inside it are left out.
    /// Nothing at `path` measures 0.
    pub fn measure(&mut self, path: &Path, count: Count) -> u64 {
        if Instant::now() >= self.deadline {
            self.is_complete = false;
            return 0;
        }
        let Ok(name) = CString::new(path.as_os_str().as_bytes()) else {
            self.is_complete = false;
            return 0;
        };
        let stat = match lstat_at(libc::AT_FDCWD, &name) {
            Ok(stat) => stat,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return 0,
            Err(_) => {
                self.is_complete = false;
                return 0;
            }
        };
        let device = device_of(&stat);
        let own = self.entry_size(libc::AT_FDCWD, &name, &stat, count);
        if !is_directory(&stat) {
            return own;
        }
        match Folder::open_at(libc::AT_FDCWD, &name) {
            Ok(folder) => own.saturating_add(self.walk(folder, device, count)),
            Err(error) => {
                self.note_failure(&error);
                own
            }
        }
    }

    fn walk(&mut self, root: Folder, device: u64, count: Count) -> u64 {
        let mut total = 0_u64;
        let mut stack = vec![root];
        while let Some(folder) = stack.last_mut() {
            if Instant::now() >= self.deadline {
                self.is_complete = false;
                break;
            }
            let name = match folder.next_name() {
                Ok(Some(name)) => name,
                Ok(None) => {
                    stack.pop();
                    continue;
                }
                Err(error) => {
                    self.note_failure(&error);
                    stack.pop();
                    continue;
                }
            };
            let parent = folder.fd();
            let stat = match lstat_at(parent, &name) {
                Ok(stat) => stat,
                Err(error) => {
                    self.note_failure(&error);
                    continue;
                }
            };
            if device_of(&stat) != device {
                continue;
            }
            total = total.saturating_add(self.entry_size(parent, &name, &stat, count));
            if !is_directory(&stat) {
                continue;
            }
            if stack.len() >= MAX_DEPTH {
                self.is_complete = false;
                continue;
            }
            match Folder::open_at(parent, &name) {
                Ok(child) => stack.push(child),
                Err(error) => self.note_failure(&error),
            }
        }
        total
    }

    fn entry_size(&mut self, parent: RawFd, name: &CStr, stat: &libc::stat, count: Count) -> u64 {
        let is_file = stat.st_mode & libc::S_IFMT == libc::S_IFREG;
        if is_file && stat.st_nlink > 1 && !self.linked.insert((device_of(stat), stat.st_ino)) {
            return 0;
        }
        let allocated = allocated_bytes(stat);
        if !is_file || count == Count::Allocated {
            return allocated;
        }
        match private_bytes_at(parent, name) {
            Ok(Some(private)) => private.min(allocated),
            Ok(None) => allocated,
            Err(error) => {
                self.note_failure(&error);
                allocated
            }
        }
    }

    /// Something vanishing while it is measured is no gap; anything else is.
    fn note_failure(&mut self, error: &io::Error) {
        if error.kind() != io::ErrorKind::NotFound {
            self.is_complete = false;
        }
    }
}

/// Bytes of the regular file at `path` that no other file shares (an APFS clone's own blocks),
/// or `None` when its volume cannot tell. A symbolic link at `path` is not followed.
pub fn private_size(path: &Path) -> io::Result<Option<u64>> {
    let name = CString::new(path.as_os_str().as_bytes())?;
    private_bytes_at(libc::AT_FDCWD, &name)
}

/// An open folder being read, one entry name at a time.
struct Folder {
    dir: NonNull<libc::DIR>,
}

impl Folder {
    /// Opens `name` relative to `parent` without following a symbolic link there.
    fn open_at(parent: RawFd, name: &CStr) -> io::Result<Self> {
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `name` is NUL-terminated and `parent` is AT_FDCWD or a descriptor of a
        // folder this walk holds open.
        let fd = unsafe { libc::openat(parent, name.as_ptr(), flags) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` was just opened and is owned here; on success the DIR takes it over.
        let dir = unsafe { libc::fdopendir(fd) };
        match NonNull::new(dir) {
            Some(dir) => Ok(Self { dir }),
            None => {
                let error = io::Error::last_os_error();
                // SAFETY: fdopendir failed, so `fd` is still ours to close.
                unsafe { libc::close(fd) };
                Err(error)
            }
        }
    }

    fn fd(&self) -> RawFd {
        // SAFETY: `dir` stays open until this folder is dropped.
        unsafe { libc::dirfd(self.dir.as_ptr()) }
    }

    /// The next entry other than `.` and `..`, or `None` at the end.
    fn next_name(&mut self) -> io::Result<Option<CString>> {
        loop {
            nix::errno::Errno::clear();
            // SAFETY: `dir` is open and only this folder reads it.
            let entry = unsafe { libc::readdir(self.dir.as_ptr()) };
            if entry.is_null() {
                let error = io::Error::last_os_error();
                return match error.raw_os_error() {
                    Some(0) | None => Ok(None),
                    Some(_) => Err(error),
                };
            }
            // SAFETY: readdir returned an entry whose name is NUL-terminated; it stays valid
            // until the next readdir on this DIR, and the name is copied before that.
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            if name != c"." && name != c".." {
                return Ok(Some(name.to_owned()));
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // SAFETY: `dir` is open and is closed exactly once, here.
        unsafe { libc::closedir(self.dir.as_ptr()) };
    }
}

fn lstat_at(parent: RawFd, name: &CStr) -> io::Result<libc::stat> {
    let mut stat = mem::MaybeUninit::<libc::stat>::zeroed();
    // SAFETY: `name` is NUL-terminated, `parent` is AT_FDCWD or an open folder, and `stat` is
    // valid for writing one record.
    let result = unsafe {
        libc::fstatat(
            parent,
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the record started zeroed and fstatat filled it in; every bit pattern is valid.
    Ok(unsafe { stat.assume_init() })
}

/// No file system here says how much of a file is its own.
#[cfg(target_os = "linux")]
fn private_bytes_at(_parent: RawFd, _name: &CStr) -> io::Result<Option<u64>> {
    Ok(None)
}

/// The private size from `getattrlist`, or `None` when the volume does not report it.
#[cfg(target_os = "macos")]
fn private_bytes_at(parent: RawFd, name: &CStr) -> io::Result<Option<u64>> {
    let mut request = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        // With FSOPT_ATTR_CMN_EXTENDED this field holds the extended common attributes.
        forkattr: libc::ATTR_CMNEXT_PRIVATESIZE,
    };
    let mut reply = [0_u8; REPLY_LEN];
    let options = libc::FSOPT_NOFOLLOW | libc::FSOPT_ATTR_CMN_EXTENDED;
    // SAFETY: `name` is NUL-terminated, `parent` is AT_FDCWD or an open folder, `request`
    // is a valid attribute list, and the kernel writes at most `reply.len()` bytes.
    let result = unsafe {
        libc::getattrlistat(
            parent,
            name.as_ptr(),
            (&raw mut request).cast(),
            reply.as_mut_ptr().cast(),
            reply.len(),
            libc::c_ulong::from(options),
        )
    };
    if result != 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ENOTSUP | libc::EINVAL) => Ok(None),
            _ => Err(error),
        };
    }
    Ok(parse_private_size(&reply))
}

/// Reads the reply: its length, the attribute set it returned, then the private size if the
/// set says it is there.
#[cfg(target_os = "macos")]
fn parse_private_size(reply: &[u8; REPLY_LEN]) -> Option<u64> {
    let word = |offset: usize| -> Option<u32> {
        let bytes = reply.get(offset..offset + 4)?;
        Some(u32::from_ne_bytes(bytes.try_into().ok()?))
    };
    let length = usize::try_from(word(0)?).ok()?;
    // The returned set's fields: common, volume, folder, file, then the extended common ones.
    let returned_extended = word(4 + 16)?;
    if returned_extended & libc::ATTR_CMNEXT_PRIVATESIZE == 0 || length < REPLY_LEN {
        return None;
    }
    let size = reply.get(REPLY_LEN - 8..REPLY_LEN)?;
    let size = i64::from_ne_bytes(size.try_into().ok()?);
    u64::try_from(size).ok()
}

fn allocated_bytes(stat: &libc::stat) -> u64 {
    u64::try_from(stat.st_blocks)
        .unwrap_or(0)
        .saturating_mul(512)
}

fn device_of(stat: &libc::stat) -> u64 {
    // Device numbers are opaque; only equality matters.
    stat.st_dev as u32 as u64
}

fn is_directory(stat: &libc::stat) -> bool {
    stat.st_mode & libc::S_IFMT == libc::S_IFDIR
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn random_file(path: &Path, mebibytes: u64) {
        let mut file = fs::File::create(path).unwrap();
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut chunk = vec![0_u8; MIB as usize];
        for _ in 0..mebibytes {
            for byte in &mut chunk {
                // Incompressible data, so the volume really allocates it.
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *byte = state as u8;
            }
            file.write_all(&chunk).unwrap();
        }
        file.sync_all().unwrap();
    }

    /// `cp -c` clones with clonefile(2); `None` when the volume cannot clone.
    fn clone_file(from: &Path, to: &Path) -> Option<()> {
        let mut command = Command::new("/bin/cp");
        command.arg("-c").arg(from).arg(to);
        let output = crate::std_child_output(&mut command).ok()?;
        output.status.success().then_some(())
    }

    fn allocated(path: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        fs::symlink_metadata(path).unwrap().blocks() * 512
    }

    fn meter() -> DiskMeter {
        DiskMeter::new(Duration::from_secs(30))
    }

    #[test]
    fn a_clone_counts_only_the_blocks_it_does_not_share() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("base.img");
        let copy = dir.path().join("clone.img");
        random_file(&original, 8);
        if clone_file(&original, &copy).is_none() {
            eprintln!("skipped: this volume cannot clone files");
            return;
        }
        let Some(private) = private_size(&copy).unwrap() else {
            eprintln!("skipped: this volume does not report private sizes");
            return;
        };
        // Everything is shared right after cloning.
        assert!(private < MIB, "{private}");
        assert!(allocated(&copy) >= 8 * MIB);
        // Changing a mebibyte in the clone gives it a mebibyte of its own.
        let mut file = fs::OpenOptions::new().write(true).open(&copy).unwrap();
        file.write_all(&vec![0x5a; MIB as usize]).unwrap();
        file.sync_all().unwrap();
        drop(file);
        let changed = private_size(&copy).unwrap().unwrap();
        assert!((MIB..2 * MIB).contains(&changed), "{changed}");

        let mut meter = meter();
        let folder_private = meter.measure(dir.path(), Count::Private);
        // The original keeps its own copy of the changed mebibyte; the rest is shared.
        assert!(folder_private < 4 * MIB, "{folder_private}");
        let folder_allocated = meter.measure(dir.path(), Count::Allocated);
        assert!(folder_allocated >= 16 * MIB, "{folder_allocated}");
        assert!(meter.is_complete());
    }

    #[test]
    fn a_file_of_its_own_counts_whole_and_sparse_files_count_their_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("own");
        random_file(&file, 2);
        let mut meter = meter();
        let measured = meter.measure(&file, Count::Private);
        assert!((2 * MIB..3 * MIB).contains(&measured), "{measured}");
        let sparse = dir.path().join("sparse");
        fs::File::create(&sparse).unwrap().set_len(1 << 30).unwrap();
        assert!(meter.measure(&sparse, Count::Private) < MIB);
        assert!(meter.measure(&sparse, Count::Allocated) < MIB);
        assert_eq!(
            meter.measure(&dir.path().join("missing"), Count::Private),
            0
        );
        assert!(meter.is_complete());
    }

    #[test]
    fn links_are_never_followed_and_hard_links_count_once() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        random_file(&outside.join("big"), 4);
        let inside = dir.path().join("inside");
        fs::create_dir_all(inside.join("nested/deeper")).unwrap();
        random_file(&inside.join("nested/deeper/small"), 1);
        symlink(&outside, inside.join("link-to-folder")).unwrap();
        symlink(outside.join("big"), inside.join("link-to-file")).unwrap();
        fs::hard_link(
            inside.join("nested/deeper/small"),
            inside.join("nested/second-name"),
        )
        .unwrap();

        let mut meter = meter();
        let measured = meter.measure(&inside, Count::Private);
        assert!((MIB..2 * MIB).contains(&measured), "{measured}");
        // A link given as the root is measured as the link, too.
        assert!(meter.measure(&inside.join("link-to-folder"), Count::Allocated) < MIB);
        // The hard-linked file was counted already by this meter.
        let again = meter.measure(&inside.join("nested"), Count::Private);
        assert!(again < MIB, "{again}");
        assert!(meter.is_complete());
    }

    #[test]
    fn an_unreadable_folder_or_running_out_of_time_makes_it_incomplete() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        random_file(&locked.join("data"), 1);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let mut meter = meter();
        meter.measure(dir.path(), Count::Private);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!meter.is_complete());

        let mut late = DiskMeter::new(Duration::ZERO);
        let measured = late.measure(dir.path(), Count::Private);
        assert!(measured < MIB, "{measured}");
        assert!(!late.is_complete());
    }

    #[test]
    fn deep_folders_stop_at_the_depth_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut deep = PathBuf::from(dir.path());
        for _ in 0..MAX_DEPTH + 2 {
            deep.push("d");
        }
        fs::create_dir_all(&deep).unwrap();
        let mut meter = meter();
        meter.measure(dir.path(), Count::Private);
        assert!(!meter.is_complete());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn replies_without_the_private_size_are_ignored() {
        let mut reply = [0_u8; REPLY_LEN];
        reply[..4].copy_from_slice(&(REPLY_LEN as u32).to_ne_bytes());
        assert_eq!(parse_private_size(&reply), None);
        reply[20..24].copy_from_slice(&libc::ATTR_CMNEXT_PRIVATESIZE.to_ne_bytes());
        reply[24..32].copy_from_slice(&4096_i64.to_ne_bytes());
        assert_eq!(parse_private_size(&reply), Some(4096));
        reply[..4].copy_from_slice(&24_u32.to_ne_bytes());
        assert_eq!(parse_private_size(&reply), None);
    }
}
