//! macOS: the process's users from the kernel, the app bundle's identifier from Foundation, and
//! signals to the exact process id.

use std::io;
use std::path::Path;
use std::time::Duration;

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::unistd::{Pid, Uid};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSBundle, NSString};

use super::{Current, DaemonProcess, Facts, KILL_WAIT, Location, StopError, Stopped};
use crate::overrides::is_inside_app_bundle;
use crate::process::{ProcessIdentity, process_users};

pub(super) fn facts(identity: &ProcessIdentity) -> io::Result<Facts> {
    let me = Uid::effective().as_raw();
    let is_same_user =
        process_users(identity.pid)?.map(|(effective, real)| effective == me && real == me);
    let location = match identity.executable.ancestors().nth(3) {
        Some(bundle) if is_inside_app_bundle(&identity.executable) => {
            Location::Bundle(bundle_identifier(bundle))
        }
        _ => Location::Elsewhere,
    };
    Ok(Facts {
        is_same_user,
        location,
    })
}

/// Linux has no app bundles.
#[cfg(target_os = "linux")]
fn bundle_identifier(_bundle: &Path) -> Option<String> {
    None
}

/// `CFBundleIdentifier` from the bundle's `Info.plist`, binary or XML.
#[cfg(target_os = "macos")]
fn bundle_identifier(bundle: &Path) -> Option<String> {
    let path = bundle.to_str()?;
    objc2::rc::autoreleasepool(|_| {
        let bundle = NSBundle::bundleWithPath(&NSString::from_str(path))?;
        bundle
            .bundleIdentifier()
            .map(|identifier| identifier.to_string())
    })
}

pub(super) fn stop(process: &DaemonProcess, grace: Duration) -> Result<Stopped, StopError> {
    if !is_still_ours(process)? || !signal(process, Signal::SIGTERM)? {
        return Ok(Stopped::AlreadyGone);
    }
    if process.wait_until_gone(grace) {
        return Ok(Stopped::Terminated);
    }
    if !is_still_ours(process)? || !signal(process, Signal::SIGKILL)? {
        return Ok(Stopped::Terminated);
    }
    if process.wait_until_gone(KILL_WAIT) {
        Ok(Stopped::Killed)
    } else {
        Err(StopError::StillRunning)
    }
}

fn is_still_ours(process: &DaemonProcess) -> Result<bool, StopError> {
    match process.current()? {
        Current::Gone => Ok(false),
        Current::Verified => Ok(true),
        Current::Refused(refusal) => Err(StopError::NotVerified(refusal)),
    }
}

/// Signals the process itself, never its group; `false` when it has already exited.
fn signal(process: &DaemonProcess, signal: Signal) -> Result<bool, StopError> {
    let pid =
        i32::try_from(process.pid()).map_err(|error| StopError::Signal(io::Error::other(error)))?;
    match kill(Pid::from_raw(pid), signal) {
        Ok(()) => Ok(true),
        Err(Errno::ESRCH) => Ok(false),
        Err(error) => Err(StopError::Signal(error.into())),
    }
}
