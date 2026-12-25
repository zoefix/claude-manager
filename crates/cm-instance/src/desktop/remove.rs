//! Takes Claude Desktop out of a Linux whose account has no Claude any more
//! (`claude_code::remove`). What Google Chrome needs as well stays: the display program, the
//! portal's files and the packages Claude Desktop brought along.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use cm_model::DesktopApp;

use super::script::{KEYRING_PATH, LIST_PATH};
use super::updates::Opening;
use super::{LAUNCHER_PATH, STATE_PATH, scope};
use crate::error::{InstanceError, Result, excerpt};
use crate::packages::scripts::settle;
use crate::runtime::Inner;

/// Seconds are enough unless another apt is busy, which nobody waits for.
const LIMIT: Duration = Duration::from_secs(90);
const REMOVING: &str = "removing Claude Desktop";
/// What [`files_script`] prints when the package is there.
const INSTALLED: &str = "installed";

pub(crate) async fn remove(inner: &Arc<Inner>) -> Result<()> {
    if let Ok(done) = tokio::time::timeout(LIMIT, run(inner)).await {
        return done;
    }
    scope::stop(inner, DesktopApp::Claude).await?;
    Err(InstanceError::Timeout {
        operation: REMOVING,
        timeout: LIMIT,
    })
}

async fn run(inner: &Arc<Inner>) -> Result<()> {
    // Its installation ended with Claude, also one that still waited for apt. Its update gives
    // way, and none starts again.
    let _own_update = Opening::begin(inner, DesktopApp::Claude, false);
    let found = {
        // Without apt's turn: installing Google Chrome may keep that for minutes.
        let _scope = inner.desktop_scope.lock().await;
        scope::stop(inner, DesktopApp::Claude).await?;
        in_linux(inner, &files_script("")).await?
    };
    if found.trim() != INSTALLED {
        return Ok(());
    }
    // Google Chrome's update gives way too, as to any other use of apt.
    let _every_update = Opening::begin(inner, DesktopApp::Claude, true);
    let _apt = inner.apt_turn.lock().await;
    let _scope = inner.desktop_scope.lock().await;
    // The first script's scope has the same name, which systemd takes a moment to forget.
    scope::stop(inner, DesktopApp::Claude).await?;
    in_linux(inner, &purge_script("")).await?;
    Ok(())
}

/// What `script` prints, run as root in Claude Desktop's scope.
async fn in_linux(inner: &Arc<Inner>, script: &str) -> Result<String> {
    let client = inner.ready_machine()?.connected_client().await?;
    let options = RunOpts {
        timeout: LIMIT,
        ..RunOpts::sudo()
    };
    let script = scope::wrap(DesktopApp::Claude, script);
    let output = client.run(&script, options).await?;
    if output.status.is_success() {
        return Ok(output.stdout_text());
    }
    Err(InstanceError::GuestCommand {
        action: REMOVING,
        detail: excerpt(&output.stderr_text()),
    })
}

/// All but the package, which needs no apt; prints [`INSTALLED`] when that is there. The
/// repository goes first, so that no apt in this Linux asks Anthropic any more whatever becomes
/// of the rest; `status` no longer takes Claude Desktop for installed.
fn files_script(root: &str) -> String {
    format!(
        r#"# cm-desktop: remove
set -eu
root={root}
rm -f -- "$root{LIST_PATH}" "$root{KEYRING_PATH}" "$root/var/lib/apt/lists"/downloads.claude.ai_*
rm -f -- "$root{LAUNCHER_PATH}" "$root{STATE_PATH}"
case "$(dpkg-query -W -f='${{db:Status-Status}}' claude-desktop 2>/dev/null)" in
"" | not-installed | config-files) ;;
*) echo {INSTALLED} ;;
esac
"#,
        root = cm_guest::quote(root),
    )
}

/// One that was stopped while dpkg unpacked it is forced out: apt could only install it again,
/// and refuses everything else, for other packages too, until that is done.
fn purge_script(root: &str) -> String {
    format!(
        r#"# cm-desktop: purge
set -eu
export DEBIAN_FRONTEND=noninteractive
root={root}
{settle}case "$(dpkg-query -W -f='${{db:Status-Eflag}}' claude-desktop 2>/dev/null)" in
reinstreq) dpkg --purge --force-remove-reinstreq claude-desktop ;;
*) apt-get -o DPkg::Lock::Timeout=600 purge -y claude-desktop ;;
esac
# apt keeps every one it downloaded.
rm -f -- "$root/var/cache/apt/archives"/claude-desktop_*.deb
"#,
        root = cm_guest::quote(root),
        settle = settle("apt-daily.service apt-daily-upgrade.service"),
    )
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use super::super::{CHROME_LAUNCHER_PATH, DISPLAY_PATH, PORTAL_PATH, PORTALS_CONF_PATH};
    use super::*;

    const STAND_IN: &str = r#"#!/bin/sh
case "${0##*/}" in
systemctl) exit 3 ;;
dpkg-query)
    case "$*" in
    *Status-Eflag*) printf '%s' "$CM_TEST_EFLAG" ;;
    *) printf '%s' "$CM_TEST_STATUS" ;;
    esac
    ;;
*) echo "${0##*/} $*" >>"$CM_TEST_LOG" ;;
esac
"#;
    const INDEX: &str = "/var/lib/apt/lists/downloads.claude.ai_claude-desktop_InRelease";
    const DOWNLOADED: &str = "/var/cache/apt/archives/claude-desktop_1.2.3_arm64.deb";
    const OURS: [&str; 5] = [LIST_PATH, KEYRING_PATH, INDEX, LAUNCHER_PATH, STATE_PATH];
    /// Google Chrome's too, or somebody else's.
    const OTHERS: [&str; 7] = [
        DISPLAY_PATH,
        CHROME_LAUNCHER_PATH,
        PORTAL_PATH,
        PORTALS_CONF_PATH,
        "/etc/apt/sources.list.d/cm-google-chrome.list",
        "/var/lib/apt/lists/deb.debian.org_debian_InRelease",
        "/var/cache/apt/archives/google-chrome-stable_1_arm64.deb",
    ];

    /// What `script` printed, and what apt and dpkg were told, for a Claude Desktop that dpkg
    /// has as `state`, its status and after a space its error flag.
    fn ran(root: &Path, script: fn(&str) -> String, state: &str) -> (String, String) {
        let (status, flag) = state.split_once(' ').unwrap_or((state, "ok"));
        let bin = root.parent().unwrap().join("bin");
        fs::create_dir_all(&bin).unwrap();
        for name in ["systemctl", "dpkg-query", "dpkg", "apt-get", "sleep"] {
            let path = bin.join(name);
            fs::write(&path, STAND_IN).unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
        }
        let log = root.parent().unwrap().join("log");
        let _ = fs::remove_file(&log);
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(script(root.to_str().unwrap()))
            .env("CM_TEST_EFLAG", flag)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("CM_TEST_LOG", &log)
            .env("CM_TEST_STATUS", status)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = cm_platform::spawn_std_child(&mut command)
            .unwrap()
            .wait_with_output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        (
            String::from_utf8(output.stdout).unwrap(),
            fs::read_to_string(log).unwrap_or_default(),
        )
    }

    fn in_root(root: &Path, path: &str) -> PathBuf {
        root.join(path.trim_start_matches('/'))
    }

    #[test]
    fn claude_desktop_goes_and_what_chrome_needs_stays() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("a root");
        for path in OURS.iter().chain(&OTHERS).chain([&DOWNLOADED]) {
            let path = in_root(&root, path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "content").unwrap();
        }
        let (printed, told) = ran(&root, files_script, "installed");
        assert_eq!((printed.trim(), &*told), (INSTALLED, ""), "apt may be busy");
        for path in OURS {
            assert!(!in_root(&root, path).exists(), "{path}");
        }
        assert_eq!(
            ran(&root, purge_script, "installed").1,
            "dpkg --configure -a\napt-get -o DPkg::Lock::Timeout=600 purge -y claude-desktop\n"
        );
        assert!(!in_root(&root, DOWNLOADED).exists());
        for path in OTHERS {
            assert!(in_root(&root, path).exists(), "{path}");
        }
        for status in ["", "not-installed", "config-files"] {
            let (printed, told) = ran(&root, files_script, status);
            assert_eq!((&*printed, &*told), ("", ""), "{status}: nothing for apt");
        }
        // As an installation that was cut short leaves it.
        for state in ["half-installed reinstreq", "unpacked", "half-configured"] {
            let (printed, _) = ran(&root, files_script, state);
            assert_eq!(printed.trim(), INSTALLED, "{state}");
        }
        assert_eq!(
            ran(&root, purge_script, "half-installed reinstreq").1,
            "dpkg --configure -a\ndpkg --purge --force-remove-reinstreq claude-desktop\n",
            "apt refuses"
        );
    }
}
