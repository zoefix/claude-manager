//! Starting a detached program with `posix_spawn`.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::ptr;

/// From `<sys/spawn.h>`; the libc crate does not define it for Apple targets.
const POSIX_SPAWN_SETSID: libc::c_int = 0x0400;

const DEV_NULL: &CStr = c"/dev/null";
const ROOT: &CStr = c"/";
const DISCLAIM_SYMBOL: &CStr = c"responsibility_spawnattrs_setdisclaim";

type DisclaimFn = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, libc::c_int) -> libc::c_int;

/// Starts `program` in a new session with stdio on `/dev/null`, no inherited descriptors,
/// default signal handling, and only the environment variables that `keep_env` accepts. It runs
/// in the root folder: in the caller's, it would keep the disk that one is on from being ejected
/// for as long as it runs. The child disclaims responsibility, so macOS privacy prompts name it
/// rather than whichever terminal or app started it. Returns the child's process id; the caller
/// must reap it.
#[allow(clippy::disallowed_methods)] // posix_spawn with POSIX_SPAWN_CLOEXEC_DEFAULT.
pub fn spawn_detached(
    program: &Path,
    args: &[&OsStr],
    keep_env: impl Fn(&OsStr) -> bool,
) -> io::Result<u32> {
    let program = std::path::absolute(program)?;
    let path = CString::new(program.as_os_str().as_bytes())?;
    let argv: Vec<CString> = std::iter::once(program.as_os_str())
        .chain(args.iter().copied())
        .map(|arg| CString::new(arg.as_bytes()))
        .collect::<Result<_, _>>()?;
    let envp: Vec<CString> = std::env::vars_os()
        .filter(|(key, _)| keep_env(key))
        .map(|(key, value)| {
            let mut entry = key.into_vec();
            entry.push(b'=');
            entry.extend(value.into_vec());
            CString::new(entry)
        })
        .collect::<Result<_, _>>()?;
    let argv_ptrs = null_terminated(&argv);
    let envp_ptrs = null_terminated(&envp);

    let mut attributes = SpawnAttributes::new()?;
    attributes.configure()?;
    let mut actions = FileActions::new()?;
    actions.open_dev_null()?;
    actions.enter_root()?;

    let mut pid: libc::pid_t = 0;
    // SAFETY: every pointer refers to a live, initialized value owned by this frame; the
    // argument and environment arrays are NUL-terminated arrays of NUL-terminated strings.
    let status = unsafe {
        libc::posix_spawn(
            &mut pid,
            path.as_ptr(),
            &actions.raw,
            &attributes.raw,
            argv_ptrs.as_ptr(),
            envp_ptrs.as_ptr(),
        )
    };
    check(status)?;
    u32::try_from(pid).map_err(io::Error::other)
}

fn null_terminated(strings: &[CString]) -> Vec<*mut libc::c_char> {
    strings
        .iter()
        .map(|string| string.as_ptr().cast_mut())
        .chain(std::iter::once(ptr::null_mut()))
        .collect()
}

fn check(status: libc::c_int) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status))
    }
}

struct SpawnAttributes {
    raw: libc::posix_spawnattr_t,
}

impl SpawnAttributes {
    fn new() -> io::Result<Self> {
        let mut raw = MaybeUninit::uninit();
        // SAFETY: `raw` is valid for writes; on success it is initialized.
        check(unsafe { libc::posix_spawnattr_init(raw.as_mut_ptr()) })?;
        // SAFETY: initialized by the successful call above.
        Ok(Self {
            raw: unsafe { raw.assume_init() },
        })
    }

    fn configure(&mut self) -> io::Result<()> {
        let flags = POSIX_SPAWN_SETSID
            | libc::POSIX_SPAWN_CLOEXEC_DEFAULT
            | libc::POSIX_SPAWN_SETSIGDEF
            | libc::POSIX_SPAWN_SETSIGMASK;
        let mut all_signals = MaybeUninit::<libc::sigset_t>::uninit();
        let mut no_signals = MaybeUninit::<libc::sigset_t>::uninit();
        // SAFETY: `self.raw` is initialized; the signal sets are initialized by sigfillset and
        // sigemptyset before they are read.
        unsafe {
            // The flag values fit in a c_short.
            check(libc::posix_spawnattr_setflags(
                &mut self.raw,
                flags as libc::c_short,
            ))?;
            libc::sigfillset(all_signals.as_mut_ptr());
            libc::sigemptyset(no_signals.as_mut_ptr());
            check(libc::posix_spawnattr_setsigdefault(
                &mut self.raw,
                all_signals.as_ptr(),
            ))?;
            check(libc::posix_spawnattr_setsigmask(
                &mut self.raw,
                no_signals.as_ptr(),
            ))?;
        }
        self.disclaim();
        Ok(())
    }

    /// Best effort: the call is private API, so it is looked up at run time and skipped when
    /// missing.
    fn disclaim(&mut self) {
        // SAFETY: dlsym with RTLD_DEFAULT and a NUL-terminated name has no other requirements.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, DISCLAIM_SYMBOL.as_ptr()) };
        if symbol.is_null() {
            tracing::debug!("responsibility_spawnattrs_setdisclaim is unavailable");
            return;
        }
        // SAFETY: the symbol has this signature on every macOS release that exports it.
        let disclaim = unsafe { std::mem::transmute::<*mut libc::c_void, DisclaimFn>(symbol) };
        // SAFETY: `self.raw` is an initialized spawn attribute object.
        let status = unsafe { disclaim(&mut self.raw, 1) };
        if status != 0 {
            tracing::debug!(status, "could not disclaim responsibility");
        }
    }
}

impl Drop for SpawnAttributes {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was initialized in `new` and is destroyed exactly once.
        unsafe {
            libc::posix_spawnattr_destroy(&mut self.raw);
        }
    }
}

struct FileActions {
    raw: libc::posix_spawn_file_actions_t,
}

impl FileActions {
    fn new() -> io::Result<Self> {
        let mut raw = MaybeUninit::uninit();
        // SAFETY: `raw` is valid for writes; on success it is initialized.
        check(unsafe { libc::posix_spawn_file_actions_init(raw.as_mut_ptr()) })?;
        // SAFETY: initialized by the successful call above.
        Ok(Self {
            raw: unsafe { raw.assume_init() },
        })
    }

    fn open_dev_null(&mut self) -> io::Result<()> {
        for (fd, flags) in [
            (libc::STDIN_FILENO, libc::O_RDONLY),
            (libc::STDOUT_FILENO, libc::O_WRONLY),
            (libc::STDERR_FILENO, libc::O_WRONLY),
        ] {
            // SAFETY: `self.raw` is initialized and DEV_NULL is NUL-terminated and static.
            check(unsafe {
                libc::posix_spawn_file_actions_addopen(
                    &mut self.raw,
                    fd,
                    DEV_NULL.as_ptr(),
                    flags,
                    0,
                )
            })?;
        }
        Ok(())
    }

    fn enter_root(&mut self) -> io::Result<()> {
        // SAFETY: `self.raw` is initialized and ROOT is NUL-terminated and static.
        check(unsafe { libc::posix_spawn_file_actions_addchdir_np(&mut self.raw, ROOT.as_ptr()) })
    }
}

impl Drop for FileActions {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was initialized in `new` and is destroyed exactly once.
        unsafe {
            libc::posix_spawn_file_actions_destroy(&mut self.raw);
        }
    }
}
