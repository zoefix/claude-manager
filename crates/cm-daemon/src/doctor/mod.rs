//! `system.doctor`: everything accounts depend on, checked at once. Each outside program, the
//! keychain and the other disks that accounts' disks are on get a time limit, so a stuck one can't
//! hold up the answer.

mod checks;
#[cfg(unix)]
mod helper;
mod locations;
mod terminal;

use std::fs;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_platform::{Paths, hypervisor_status, volume_info};
#[cfg(unix)]
use cm_platform::{code_signature, filevault_status};
use cm_proto::{ApiError, Check};
#[cfg(unix)]
use nix::unistd::geteuid;

#[cfg(unix)]
use self::checks::PrivatePath;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::shortcuts;

/// How long diskutil and the keychain get to answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(unix)]
const CODESIGN_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(unix)]
const HELPER_NAME: &str = "cm-vmhelper";
/// Longest text read from `components/linux/current`.
const MAX_VERSION_LEN: u64 = 64;

pub(crate) async fn run(daemon: &Daemon) -> Result<Vec<Check>, ApiError> {
    let paths = daemon.paths.clone();
    let home = daemon.shortcuts.home().to_owned();
    let machine = tokio::task::spawn_blocking({
        let home = home.clone();
        move || machine_checks(&paths, &home)
    });
    let (machine, locations, keychain, shortcuts) = tokio::join!(
        machine,
        locations::run(daemon),
        keychain(daemon),
        shortcuts::status(daemon)
    );
    let mut all = machine.map_err(api)?;
    all.extend(locations);
    // Every proxy but a SOCKS5 server without a front node needs the proxy engine; a missing
    // one is said here until it has a check of its own.
    let engine = if daemon.proxy_cores.is_installed() {
        "installed"
    } else {
        "missing"
    };
    all.push(checks::daemon().with_param("proxyEngine", engine));
    all.push(keychain);
    match shortcuts {
        Ok(shortcuts) => {
            all.push(terminal::shortcuts(&shortcuts, &home));
            all.push(terminal::shortcuts_path(&shortcuts, &home));
        }
        Err(error) => {
            tracing::warn!(code = %error.code, "could not check the terminal commands");
            all.extend(terminal::unknown());
        }
    }
    all.sort_by_key(|check| check.id);
    Ok(all)
}

/// Facts about the Mac and the data folder. Blocking.
#[cfg(unix)]
fn machine_checks(paths: &Paths, home: &Path) -> Vec<Check> {
    let volume = volume_info(paths.data_dir());
    let filevault = volume
        .as_ref()
        .ok()
        .and_then(|volume| filevault_status(&volume.mount_point, ANSWER_TIMEOUT).ok())
        .flatten();
    let qemu = find_helper()
        .and_then(|helper| qemu_beside(&helper))
        .map(|qemu| {
            let signature = code_signature(&qemu, CODESIGN_TIMEOUT);
            (qemu, signature)
        });
    vec![
        checks::data_dir(&private_paths(paths), geteuid().as_raw(), home),
        checks::disk_space(volume.map(|volume| volume.available_bytes)),
        checks::filevault(filevault),
        checks::virtualization(&hypervisor_status()),
        helper::vm_helper(qemu, home),
        checks::linux_image(installed_image(&paths.components_dir())),
    ]
}

#[cfg(target_os = "macos")]
fn qemu_beside(helper: &Path) -> Option<PathBuf> {
    let assets = cm_vm::qemu::MacAssets::around_helper(helper).ok()?;
    Some(assets.qemu)
}

/// Accounts do not run on Linux.
#[cfg(target_os = "linux")]
fn qemu_beside(_helper: &Path) -> Option<PathBuf> {
    None
}

#[cfg(unix)]
fn private_paths(paths: &Paths) -> Vec<PrivatePath> {
    [
        (paths.data_dir().to_owned(), 0o700),
        (paths.run_dir(), 0o700),
        (paths.socket(), 0o600),
    ]
    .into_iter()
    .map(|(path, mode)| PrivatePath {
        found: fs::symlink_metadata(&path).map(|found| (found.uid(), found.mode() & 0o7777)),
        path,
        mode,
    })
    .collect()
}

/// Looks something up without creating anything; a keychain waiting to be unlocked counts as
/// no answer.
async fn keychain(daemon: &Daemon) -> Check {
    let secrets = Arc::clone(&daemon.secrets);
    let lookup = tokio::task::spawn_blocking(move || secrets.check_access());
    let answer = match tokio::time::timeout(ANSWER_TIMEOUT, lookup).await {
        Ok(Ok(result)) => Some(result),
        Ok(Err(_)) | Err(_) => None,
    };
    checks::keychain(answer)
}

/// The VM helper: `$CM_VMHELPER` (ignored by the installed app), next to this program, or in
/// the app bundle's `Helpers`.
#[cfg(unix)]
pub(crate) fn find_helper() -> Option<PathBuf> {
    if let Some(path) = cm_platform::env_override(cm_platform::EnvOverride::VmHelper)
        .filter(|path| !path.is_empty())
    {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path);
    }
    let current = std::env::current_exe().ok()?;
    let current = fs::canonicalize(&current).unwrap_or(current);
    let dir = current.parent()?;
    [
        dir.join(HELPER_NAME),
        dir.join("../Helpers").join(HELPER_NAME),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

/// The version named by `linux/current`, when its disk image is in place.
fn installed_image(components: &Path) -> Option<String> {
    let linux = components.join("linux");
    let mut text = String::new();
    fs::File::open(linux.join("current"))
        .ok()?
        .take(MAX_VERSION_LEN)
        .read_to_string(&mut text)
        .ok()?;
    let version = text.trim();
    let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let is_valid = version
        .split_once('-')
        .is_some_and(|(date, build)| date.len() == 8 && is_digits(date) && is_digits(build));
    (is_valid && linux.join(version).join("disk.raw").is_file()).then(|| version.to_owned())
}

#[cfg(windows)]
fn machine_checks(paths: &Paths, _home: &Path) -> Vec<Check> {
    use cm_proto::{CheckId, CheckOutcome, CheckStatus};
    let insecure = [paths.data_dir().to_owned(), paths.run_dir()]
        .into_iter()
        .find(|path| cm_platform::check_private_directory(path).is_err());
    let runtime = cm_runtime_service::windows::InstalledRelease::current()
        .and_then(|release| cm_runtime_service::windows::verify(&release));
    vec![
        match insecure {
            None => Check::new(CheckId::DataDir, CheckStatus::Ok, CheckOutcome::Ok),
            // Windows has no permission bits; the folder's ACL is what lets others in.
            Some(path) => Check::new(CheckId::DataDir, CheckStatus::Error, CheckOutcome::Insecure)
                .with_param("path", path.display().to_string())
                .with_param("mode", "ACL"),
        },
        checks::disk_space(volume_info(paths.data_dir()).map(|volume| volume.available_bytes)),
        checks::filevault(None),
        checks::windows_virtualization(&hypervisor_status()),
        Check::new(
            CheckId::VmHelper,
            if runtime.is_ok() {
                CheckStatus::Ok
            } else {
                CheckStatus::Error
            },
            // The signed release or its runtime service is missing or altered: reinstall.
            if runtime.is_ok() {
                CheckOutcome::Ok
            } else {
                CheckOutcome::Missing
            },
        ),
        checks::linux_image(installed_image(&paths.components_dir())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_current_base_image_only_when_its_disk_is_there() {
        let components = tempfile::TempDir::new().unwrap();
        let linux = components.path().join("linux");
        fs::create_dir_all(linux.join("20261001-2")).unwrap();
        assert_eq!(installed_image(components.path()), None);
        fs::write(linux.join("current"), "20261001-2\n").unwrap();
        assert_eq!(installed_image(components.path()), None);
        fs::write(linux.join("20261001-2/disk.raw"), "").unwrap();
        assert_eq!(
            installed_image(components.path()).as_deref(),
            Some("20261001-2")
        );
        fs::write(linux.join("current"), "../../etc\n").unwrap();
        assert_eq!(installed_image(components.path()), None);
    }
}
