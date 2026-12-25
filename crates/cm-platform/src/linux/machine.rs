//! Facts about this computer. Accounts cannot run on Linux, so what they would need is not there.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::bounded::CommandError;
use crate::hypervisor::HypervisorStatus;
use crate::linux::{unsupported, volumes::volume_at};

/// The volume holding a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    /// Where the volume is mounted, such as `/home`.
    pub mount_point: PathBuf,
    /// Bytes available to unprivileged users.
    pub available_bytes: u64,
}

/// The volume holding `path`. Errors are the OS error, such as `NotFound`.
pub fn volume_info(path: &Path) -> io::Result<VolumeInfo> {
    let volume = volume_at(path)?;
    Ok(VolumeInfo {
        mount_point: volume.mount_point,
        available_bytes: volume.available_bytes,
    })
}

pub fn is_hypervisor_supported() -> io::Result<bool> {
    Err(unsupported("running accounts"))
}

pub fn hypervisor_status() -> HypervisorStatus {
    HypervisorStatus::Unknown(unsupported("running accounts"))
}

/// A Mac's own hardware, as the system describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostHardware {
    pub model_name: String,
    pub model_id: String,
    pub chip: String,
    pub firmware: String,
}

/// `Ok(None)`: the system does not describe itself the way a Mac does.
pub fn host_hardware() -> Result<Option<HostHardware>, CommandError> {
    Ok(None)
}

/// `Ok(None)`: there is no FileVault to ask about.
pub fn filevault_status(
    _mount_point: &Path,
    _timeout: Duration,
) -> Result<Option<bool>, CommandError> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_the_volume_holding_a_folder() {
        let dir = tempfile::TempDir::new().unwrap();
        let volume = volume_info(dir.path()).unwrap();
        assert!(volume.mount_point.is_absolute(), "{volume:?}");
        assert!(volume.available_bytes > 0, "{volume:?}");
        let error = volume_info(&dir.path().join("missing")).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ENOENT));
    }

    #[test]
    fn says_that_accounts_cannot_run_here() {
        let error = is_hypervisor_supported().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert!(!hypervisor_status().is_ready());
    }
}
