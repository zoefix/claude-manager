//! Starting a detached program with `fork` and `exec`.
#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// The signals that existed before real-time ones, which nothing here changes.
const SIGNALS: std::ops::RangeInclusive<libc::c_int> = 1..=31;

/// Starts `program` in a new session with stdio on `/dev/null`, no inherited descriptors,
/// default signal handling, and only the environment variables that `keep_env` accepts. It runs
/// in the root folder. Returns the child's process id; the caller must reap it.
pub fn spawn_detached(
    program: &Path,
    args: &[&OsStr],
    keep_env: impl Fn(&OsStr) -> bool,
) -> io::Result<u32> {
    let mut command = Command::new(std::path::absolute(program)?);
    command
        .args(args)
        .env_clear()
        .envs(std::env::vars_os().filter(|(key, _)| keep_env(key)))
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: the hook runs in the child between fork and exec and only makes system calls.
    unsafe {
        command.pre_exec(|| {
            for signal in SIGNALS {
                // Two of them refuse, which are never handled anyway.
                libc::signal(signal, libc::SIG_DFL);
            }
            nix::unistd::setsid()?;
            Ok(())
        });
    }
    Ok(crate::child::spawn_std_child(&mut command)?.id())
}
