use crate::error::{InstanceError, Result};

pub(super) fn at<T, E: Into<InstanceError>>(
    stage: &'static str,
    result: std::result::Result<T, E>,
) -> Result<T> {
    result.map_err(|error| {
        let error = error.into();
        let (kind, context, os_error) = fields(&error);
        tracing::warn!(
            stage,
            kind,
            context,
            os_error,
            "account environment export failed"
        );
        error
    })
}

fn fields(error: &InstanceError) -> (&'static str, Option<&'static str>, Option<i32>) {
    match error {
        InstanceError::Io { context, source } => ("io", Some(context), source.raw_os_error()),
        InstanceError::Disk(cm_vm::disk::DiskError::Io { context, source }) => {
            ("disk_io", Some(context), source.raw_os_error())
        }
        InstanceError::Vm(cm_vm::VmError::Io { context, source }) => {
            ("vm_io", Some(context), source.raw_os_error())
        }
        InstanceError::Guest(cm_guest::GuestError::Io { context, source }) => {
            ("guest_io", Some(context), source.raw_os_error())
        }
        InstanceError::Busy(_) => ("busy", None, None),
        InstanceError::CopyRestricted => ("copy_restricted", None, None),
        InstanceError::CodexWorktreesLeftOut(_) => ("codex_worktrees_left_out", None, None),
        InstanceError::CodexSignInInKeyring => ("codex_sign_in_in_keyring", None, None),
        InstanceError::NotEnoughHostDisk { .. } => ("not_enough_host_disk", None, None),
        InstanceError::NotCreated => ("not_created", None, None),
        InstanceError::DiskLocationMissing { source, .. } => {
            ("disk_location_missing", None, source.raw_os_error())
        }
        InstanceError::NoBaseImage => ("no_base_image", None, None),
        InstanceError::GuestCommand { action, .. } => ("guest_command", Some(action), None),
        InstanceError::Timeout { operation, .. } => ("timeout", Some(operation), None),
        InstanceError::Disk(_) => ("disk", None, None),
        InstanceError::Vm(_) => ("vm", None, None),
        InstanceError::Guest(_) => ("guest", None, None),
        InstanceError::Image(_) => ("image", None, None),
        InstanceError::Seed(_) => ("seed", None, None),
        InstanceError::Record(_) | InstanceError::RecordFormat(_) => ("record", None, None),
        _ => ("instance", None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_omit_dynamic_error_contents() {
        let error = InstanceError::Io {
            context: "opening a disk",
            source: std::io::Error::other("private-path-and-token"),
        };
        assert_eq!(fields(&error), ("io", Some("opening a disk"), None));
        let error = InstanceError::GuestCommand {
            action: "copying the disk",
            detail: "private-guest-output".into(),
        };
        assert_eq!(
            fields(&error),
            ("guest_command", Some("copying the disk"), None)
        );
        assert_eq!(
            fields(&InstanceError::Record("private-config".into())),
            ("record", None, None)
        );
        let error = InstanceError::DiskLocationMissing {
            root: "/private-disk".into(),
            source: std::io::Error::from_raw_os_error(2),
        };
        assert_eq!(fields(&error), ("disk_location_missing", None, Some(2)));
    }
}
