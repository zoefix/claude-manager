#![allow(unsafe_code)]
use super::*;
#[cfg(unix)]
pub(super) fn prepare_sparse(_file: &File) -> std::io::Result<()> {
    Ok(())
}
#[cfg(unix)]
pub(super) fn protect(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
}
#[cfg(unix)]
pub(super) fn check_directory(metadata: &Metadata) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    require(
        metadata.uid() == nix::unistd::geteuid().as_raw() && metadata.mode() & 0o022 == 0,
        "unsafe directory owner or permissions",
    )
}
#[cfg(unix)]
pub(super) fn check_file(_file: &File, metadata: &Metadata) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    require(
        metadata.nlink() == 1 && metadata.uid() == nix::unistd::geteuid().as_raw(),
        "unsafe file owner or hard link",
    )
}
#[cfg(unix)]
pub(super) fn identity(file: &File) -> std::io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata()?;
    Ok(Identity {
        device: m.dev(),
        inode: m.ino(),
    })
}
#[cfg(target_os = "macos")]
pub(super) fn rename_exclusive(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let source = CString::new(source.as_os_str().as_bytes())?;
    let target = CString::new(target.as_os_str().as_bytes())?;
    // SAFETY: Both strings are NUL-terminated, and RENAME_EXCL forbids replacement.
    if unsafe { libc::renamex_np(source.as_ptr(), target.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
#[cfg(target_os = "linux")]
pub(super) fn rename_exclusive(source: &Path, target: &Path) -> std::io::Result<()> {
    use nix::fcntl::{AT_FDCWD, RenameFlags, renameat2};
    let flags = RenameFlags::RENAME_NOREPLACE;
    Ok(renameat2(AT_FDCWD, source, AT_FDCWD, target, flags)?)
}
#[cfg(windows)]
const RENAME_RETRY: std::time::Duration = std::time::Duration::from_millis(250);
#[cfg(windows)]
const RENAME_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);
#[cfg(windows)]
#[repr(C)]
struct Information {
    attributes: u32,
    creation: [u32; 2],
    access: [u32; 2],
    write: [u32; 2],
    volume: u32,
    size_high: u32,
    size_low: u32,
    links: u32,
    index_high: u32,
    index_low: u32,
}
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandle(
        handle: *mut std::ffi::c_void,
        information: *mut Information,
    ) -> i32;
    fn DeviceIoControl(
        handle: *mut std::ffi::c_void,
        code: u32,
        input: *mut std::ffi::c_void,
        input_size: u32,
        output: *mut std::ffi::c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
    fn MoveFileExW(source: *const u16, target: *const u16, flags: u32) -> i32;
}
#[cfg(windows)]
pub(super) fn prepare_sparse(file: &File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    let mut returned = 0;
    // SAFETY: FSCTL_SET_SPARSE accepts no input or output buffer; the handle is live.
    if unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            0x000900c4,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    } == 0
    {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(windows)]
pub(super) fn protect(options: &mut OpenOptions) {
    use std::os::windows::fs::OpenOptionsExt;
    options.custom_flags(0x00200000);
}
#[cfg(windows)]
pub(super) fn check_directory(metadata: &Metadata) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    require(metadata.file_attributes() & 0x400 == 0, "reparse directory")
}
#[cfg(windows)]
fn information(file: &File) -> std::io::Result<Information> {
    use std::os::windows::io::AsRawHandle;
    let mut info = std::mem::MaybeUninit::<Information>::uninit();
    // SAFETY: The handle is live; the output buffer has the Windows ABI layout.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: The successful API call initialized every field.
    Ok(unsafe { info.assume_init() })
}
#[cfg(windows)]
pub(super) fn check_file(file: &File, _metadata: &Metadata) -> Result<()> {
    let info = information(file)?;
    require(
        info.links == 1 && info.attributes & 0x400 == 0,
        "unsafe reparse point or hard link",
    )?;
    cm_platform::check_owned_file(file)?;
    Ok(())
}
#[cfg(windows)]
pub(super) fn identity(file: &File) -> std::io::Result<Identity> {
    let info = information(file)?;
    Ok(Identity {
        device: u64::from(info.volume),
        inode: (u64::from(info.index_high) << 32) | u64::from(info.index_low),
    })
}
#[cfg(windows)]
pub(super) fn rename_exclusive(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let source = std::fs::canonicalize(source)?;
    let parent = target
        .parent()
        .ok_or_else(|| std::io::Error::other("missing rename parent"))?;
    let name = target
        .file_name()
        .ok_or_else(|| std::io::Error::other("missing rename name"))?;
    let target = std::fs::canonicalize(parent)?.join(name);
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let target: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    let started = std::time::Instant::now();
    loop {
        // SAFETY: Both slices are NUL-terminated paths; MOVEFILE_WRITE_THROUGH does not permit
        // replacement.
        if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 8) } != 0 {
            let waited = started.elapsed();
            if !waited.is_zero() && waited >= RENAME_RETRY {
                tracing::info!(?waited, "an account folder was busy before it could move");
            }
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if !rename_may_succeed_later(&error) || started.elapsed() >= RENAME_LIMIT {
            return Err(error);
        }
        std::thread::sleep(RENAME_RETRY);
    }
}

/// A security scanner can hold a file it just saw written, which blocks moving its folder.
#[cfg(windows)]
fn rename_may_succeed_later(error: &std::io::Error) -> bool {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    matches!(
        error.raw_os_error(),
        Some(ACCESS_DENIED | SHARING_VIOLATION)
    )
}
