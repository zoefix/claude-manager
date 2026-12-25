//! What Linux has of Claude Desktop: the packages, our files, and the stamp the install left.
//! Asked as the user, without apt, so it is quick and never waits for anything.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;

use super::script::{KEYRING_PATH, LIST_PATH};
use super::{
    ARCHITECTURES, DISPLAY_PATH, Hashes, LAUNCHER_PATH, PACKAGES, PORTAL_PATH, PORTALS_CONF_PATH,
    STATE_PATH, UPDATE_INTERVAL,
};
use crate::error::{InstanceError, Result, excerpt};
use crate::runtime::Inner;

const TIMEOUT: Duration = Duration::from_secs(30);
/// The stamp is four short lines; more is not ours.
const MAX_STAMP_BYTES: usize = 1024;

/// Prints `arch`, a `missing` line for each package or file not in place, the stamp's lines
/// after `stamp `, and the time.
pub(super) fn script() -> String {
    format!(
        r#"# cm-desktop: status
printf 'arch %s\n' "$(dpkg --print-architecture 2>/dev/null)"
for name in {packages}; do
    [ "$(dpkg-query -W -f='${{db:Status-Status}}' "$name" 2>/dev/null)" = installed ] || echo "missing $name"
done
for file in {KEYRING_PATH} {LIST_PATH}; do
    [ -s "$file" ] || echo "missing $file"
done
for file in {DISPLAY_PATH} {LAUNCHER_PATH}; do
    [ -f "$file" ] && [ -x "$file" ] && [ ! -L "$file" ] || echo "missing $file"
done
for file in {PORTAL_PATH} {PORTALS_CONF_PATH}; do
    [ -f "$file" ] && [ ! -L "$file" ] || echo "missing $file"
done
if [ -f {STATE_PATH} ] && [ ! -L {STATE_PATH} ]; then
    head -c {MAX_STAMP_BYTES} {STATE_PATH} | sed 's/^/stamp /'
fi
printf 'now %s\n' "$(date +%s)"
"#,
        packages = PACKAGES.join(" "),
    )
}

/// The status script's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Found {
    pub architecture: String,
    /// Packages and files that are not in place.
    pub missing: Vec<String>,
    pub display: Option<String>,
    pub launcher: Option<String>,
    pub portal: Option<String>,
    /// When apt last looked for a newer Claude Desktop, in Linux's seconds since 1970.
    pub checked: Option<u64>,
    pub now: Option<u64>,
}

impl Found {
    pub(super) fn parse(output: &str) -> Self {
        let mut found = Self::default();
        for line in output.lines() {
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            match key {
                "arch" => found.architecture = value.trim().to_owned(),
                "missing" => found.missing.push(value.trim().to_owned()),
                "now" => found.now = value.trim().parse().ok(),
                "stamp" => match value.split_once('=') {
                    Some(("display", hash)) => found.display = Some(hash.trim().to_owned()),
                    Some(("launcher", hash)) => found.launcher = Some(hash.trim().to_owned()),
                    Some(("portal", hash)) => found.portal = Some(hash.trim().to_owned()),
                    Some(("checked", time)) => found.checked = time.trim().parse().ok(),
                    _ => {}
                },
                _ => {}
            }
        }
        found
    }

    pub(super) fn is_supported(&self) -> bool {
        ARCHITECTURES.contains(&self.architecture.as_str())
    }

    /// Every package installed and our files exactly the ones this build ships.
    pub(super) fn is_current(&self, expected: &Hashes) -> bool {
        self.missing.is_empty()
            && self.display.as_deref() == Some(expected.display.as_str())
            && self.launcher.as_deref() == Some(expected.launcher.as_str())
            && self.portal.as_deref() == Some(expected.portal.as_str())
    }

    /// Every package, and the repository they are updated from: a removal that could not take
    /// the package out leaves it without one.
    pub(super) fn has_packages(&self) -> bool {
        PACKAGES
            .iter()
            .copied()
            .chain([KEYRING_PATH, LIST_PATH])
            .all(|wanted| !self.missing.iter().any(|missing| missing == wanted))
    }

    /// A day since apt last looked, or no telling: a stamp from a clock far ahead counts too.
    pub(super) fn is_update_due(&self) -> bool {
        let interval = UPDATE_INTERVAL.as_secs();
        match (self.checked, self.now) {
            (Some(checked), Some(now)) => {
                now.saturating_sub(checked) >= interval || checked > now.saturating_add(interval)
            }
            _ => true,
        }
    }
}

pub(super) async fn read(inner: &Arc<Inner>) -> Result<Found> {
    let machine = inner.claude_machine()?;
    let client = machine.connected_client().await?;
    let output = client
        .run(
            &script(),
            RunOpts {
                timeout: TIMEOUT,
                max_output: 16 * 1024,
                ..RunOpts::default()
            },
        )
        .await?;
    if !output.status.is_success() {
        return Err(InstanceError::GuestCommand {
            action: "checking Claude Desktop",
            detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
        });
    }
    Ok(Found::parse(&output.stdout_text()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hashes() -> Hashes {
        Hashes {
            display: "a".repeat(64),
            launcher: "b".repeat(64),
            portal: "d".repeat(64),
        }
    }

    #[test]
    fn a_complete_installation_is_current() {
        let output = format!(
            "arch arm64\nstamp display={}\nstamp launcher={}\nstamp portal={}\nstamp checked=1000\nnow 1500\n",
            "a".repeat(64),
            "b".repeat(64),
            "d".repeat(64)
        );
        let found = Found::parse(&output);
        assert!(found.is_supported());
        assert!(found.has_packages());
        assert!(found.is_current(&hashes()));
        assert!(!found.is_update_due());
    }

    #[test]
    fn a_missing_package_file_or_new_build_is_not_current() {
        let stamp = format!(
            "stamp display={}\nstamp launcher={}\nstamp portal={}\n",
            "a".repeat(64),
            "b".repeat(64),
            "d".repeat(64)
        );
        let missing = Found::parse(&format!("arch amd64\nmissing gnome-keyring\n{stamp}"));
        assert!(!missing.is_current(&hashes()));
        assert!(!missing.has_packages());
        let file = Found::parse(&format!("arch amd64\nmissing {DISPLAY_PATH}\n{stamp}"));
        assert!(!file.is_current(&hashes()));
        assert!(file.has_packages(), "only our file is missing");
        for file in [KEYRING_PATH, LIST_PATH] {
            let unlisted = Found::parse(&format!("arch amd64\nmissing {file}\n{stamp}"));
            assert!(!unlisted.is_current(&hashes()));
            assert!(!unlisted.has_packages(), "nothing would update it");
        }
        let rebuilt = Hashes {
            display: "c".repeat(64),
            ..hashes()
        };
        assert!(!Found::parse(&stamp).is_current(&rebuilt));
        assert!(Found::parse(&stamp).is_current(&hashes()));
        let portal = Found::parse(&format!("arch amd64\nmissing {PORTAL_PATH}\n{stamp}"));
        assert!(!portal.is_current(&hashes()), "a portal file is missing");
        let before = stamp.replace(&format!("stamp portal={}\n", "d".repeat(64)), "");
        assert!(
            !Found::parse(&before).is_current(&hashes()),
            "an installation from before the portal"
        );
        assert!(
            !Found::parse("arch arm64\n").is_current(&hashes()),
            "no stamp"
        );
    }

    #[test]
    fn updates_are_due_once_a_day_or_when_the_time_is_unknown() {
        let day = UPDATE_INTERVAL.as_secs();
        let at = |checked: u64, now: u64| Found {
            checked: Some(checked),
            now: Some(now),
            ..Found::default()
        };
        assert!(!at(10, 10 + day - 1).is_update_due());
        assert!(at(10, 10 + day).is_update_due());
        assert!(at(10 * day, day).is_update_due(), "a stamp from far ahead");
        assert!(!at(day + 5, day).is_update_due(), "a clock a little behind");
        assert!(Found::default().is_update_due());
    }

    #[test]
    fn only_the_architectures_anthropic_builds_for_are_supported() {
        assert!(Found::parse("arch amd64\n").is_supported());
        assert!(!Found::parse("arch armhf\n").is_supported());
        assert!(!Found::parse("arch \n").is_supported());
    }

    #[test]
    fn the_script_checks_every_package_and_both_files_without_root() {
        let script = script();
        for package in PACKAGES {
            assert!(script.contains(package), "{package}");
        }
        assert!(script.contains(DISPLAY_PATH) && script.contains(LAUNCHER_PATH));
        assert!(script.contains(PORTAL_PATH) && script.contains(PORTALS_CONF_PATH));
        assert!(script.contains(KEYRING_PATH) && script.contains(LIST_PATH));
        assert!(!script.contains("sudo") && !script.contains("apt-get"));
        assert!(script.contains("${db:Status-Status}"));
    }
}
