//! The root scripts that install and update Claude Desktop, and what their output means.
//!
//! Each starts with a `# cm-desktop:` line naming it. `root` is empty in production and a
//! scratch folder in the tests, which run the scripts with stand-ins for apt and friends.

use super::{
    DISPLAY_PATH, Hashes, LAUNCHER, LAUNCHER_PATH, LOCK_PATH, PACKAGES, PORTAL, PORTAL_PATH,
    PORTALS_CONF, PORTALS_CONF_PATH, STATE_PATH,
};
use crate::packages::scripts::{AptLine, DOWNLOAD_SIZE, parse_line, settle};

/// Anthropic's key for its Linux packages; the downloaded key must be exactly this one.
pub(super) const KEY_URL: &str = "https://downloads.claude.ai/claude-desktop/key.asc";
pub(super) const KEY_FINGERPRINT: &str = "31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE";
pub(super) const KEYRING_PATH: &str = "/usr/share/keyrings/claude-desktop-archive-keyring.asc";
pub(super) const LIST_PATH: &str = "/etc/apt/sources.list.d/claude-desktop.list";
/// Relative to apt's own folder, for an update of this list alone.
const LIST_NAME: &str = "sources.list.d/claude-desktop.list";
const REPOSITORY: &str = "deb [arch=amd64,arm64 signed-by=/usr/share/keyrings/claude-desktop-archive-keyring.asc] https://downloads.claude.ai/claude-desktop/apt/stable stable main";
/// Claude Desktop's processes, by their name.
const PROCESS_NAME: &str = "claude-desktop";
/// Outside what curl (1–99), apt (100) and the shell (126 and up) exit with.
pub(super) const EXIT_DAMAGED: u32 = 121;
pub(super) const EXIT_UNSUPPORTED: u32 = 122;
pub(super) const EXIT_SIGNING_KEY: u32 = 123;
/// The marker before a phase's name.
pub(super) const PHASE: &str = "cm-desktop-phase ";
pub(super) const DELIMITER: &str = "CM_DESKTOP_END";
/// An update's line for a newer app it downloaded and left to install once the app is closed.
pub(super) const PENDING: &str = "cm-desktop-pending";
/// `place FILE TARGET MODE`: a copy of FILE becomes TARGET at once, through a temporary name
/// of this run's own beside it. Claude Desktop's and Google Chrome's installers run apart and
/// place some of the same files (the display program, the portal's). The script's exit trap
/// removes what a run that ended in between left (`$placing`).
pub(super) const PLACE: &str = r#"placing=
place() {
    placing=$(mktemp "$2.XXXXXX")
    cat -- "$1" > "$placing"
    chmod "$3" "$placing"
    mv -f -- "$placing" "$2"
    placing=
}
"#;
/// The exit trap's part for [`PLACE`].
pub(super) const DROP_PLACING: &str = r#"[ -z "${placing:-}" ] || rm -f -- "$placing""#;

/// Where a script is. Only the network phase is watched for stalls: before it the script
/// may wait for apt's own runs, after it dpkg unpacks for minutes without the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Preparing,
    Network,
    /// dpkg is installing what apt downloaded.
    Unpacking,
    Files,
}

/// What a line of the scripts' output says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Line {
    Phase(Phase),
    /// apt will download this many bytes for the install.
    Size(u64),
    /// The update waits for the app to be closed ([`PENDING`]).
    Pending,
    /// Anything else, for the log.
    Other,
}

pub(super) fn parse(line: &str) -> Line {
    if line == PENDING {
        return Line::Pending;
    }
    match line.strip_prefix(PHASE) {
        Some("network") => return Line::Phase(Phase::Network),
        Some("files") => return Line::Phase(Phase::Files),
        _ => {}
    }
    // APT::Status-Fd: dpkg's progress follows the downloads.
    if line.starts_with("pmstatus:") {
        return Line::Phase(Phase::Unpacking);
    }
    match parse_line(line) {
        AptLine::Size(size) => Line::Size(size),
        AptLine::Percent(_) | AptLine::Other => Line::Other,
    }
}

/// Installs whatever of Claude Desktop is missing, its repository included, then our files from
/// stdin (the display program, checked against `hashes`), the launcher and the portal's files,
/// then the stamp.
pub(super) fn install(root: &str, hashes: &Hashes) -> String {
    let packages = PACKAGES.join(" ");
    let repository = cm_guest::quote(REPOSITORY);
    format!(
        r#"# cm-desktop: install
set -eu
export DEBIAN_FRONTEND=noninteractive
umask 022
{prelude}{PLACE}work=$(mktemp -d "${{TMPDIR:-/run}}/cm-desktop.XXXXXX")
trap '{DROP_PLACING}; rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
# Stdin is the display program: take all of it before anything else could read from it.
cat > "$work/display"
exec </dev/null
printf '%s  %s\n' {display} "$work/display" | sha256sum --strict --quiet -c - || {{
    echo "the display program arrived damaged" >&2
    exit {EXIT_DAMAGED}
}}
arch=$(dpkg --print-architecture)
case "$arch" in
    amd64|arm64) ;;
    *)
        echo "Claude Desktop has no Linux build for $arch" >&2
        exit {EXIT_UNSUPPORTED}
        ;;
esac
missing=
for name in {packages}; do
    [ "$(dpkg-query -W -f='${{db:Status-Status}}' "$name" 2>/dev/null)" = installed ] || missing="$missing $name"
done
if [ -n "$missing" ] || [ ! -s "$root{KEYRING_PATH}" ] || [ ! -s "$root{LIST_PATH}" ]; then
    echo "installing:$missing"
{settle}    echo "{PHASE}network"
    if ! command -v curl >/dev/null || ! command -v gpg >/dev/null || [ ! -s /etc/ssl/certs/ca-certificates.crt ]; then
        update
        apt-get -o DPkg::Lock::Timeout=600 install -y --no-install-recommends curl gnupg ca-certificates
    fi
    curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --max-filesize 65536 \
        --connect-timeout 30 --max-time 300 --retry 3 -o "$work/key.asc" {KEY_URL}
    mkdir -m 0700 "$work/gnupg"
    found=$(gpg --batch --quiet --homedir "$work/gnupg" --with-colons --show-keys "$work/key.asc" 2>/dev/null |
        awk -F: '$1 == "pub" {{ primary = 1; next }} primary && $1 == "fpr" {{ print $10 }} {{ primary = 0 }}')
    if [ "$found" != {KEY_FINGERPRINT} ]; then
        echo "the key at {KEY_URL} is not the pinned {KEY_FINGERPRINT}" >&2
        exit {EXIT_SIGNING_KEY}
    fi
    install -d -m 0755 "$root/usr/share/keyrings" "$root/etc/apt/sources.list.d"
    install -m 0644 "$work/key.asc" "$root{KEYRING_PATH}.tmp"
    mv -f "$root{KEYRING_PATH}.tmp" "$root{KEYRING_PATH}"
    printf '%s\n' {repository} > "$root{LIST_PATH}.tmp"
    chmod 0644 "$root{LIST_PATH}.tmp"
    mv -f "$root{LIST_PATH}.tmp" "$root{LIST_PATH}"
    update
    size=$(apt-get -qq --print-uris install -y --no-install-recommends {packages} | awk '{{ size += $3 }} END {{ printf "%d", size }}')
    echo "{DOWNLOAD_SIZE}$size"
    apt-get -o DPkg::Lock::Timeout=600 -o APT::Status-Fd=1 install -y --no-install-recommends {packages}
fi
echo "{PHASE}files"
make_lock
install -d -m 0755 "$root/usr/local/libexec/cm" "$root{portal_folder}"
place "$work/display" "$root{DISPLAY_PATH}" 0755
cat > "$work/launcher" <<'{DELIMITER}'
{LAUNCHER}{DELIMITER}
printf '%s  %s\n' {launcher} "$work/launcher" | sha256sum --strict --quiet -c -
place "$work/launcher" "$root{LAUNCHER_PATH}" 0755
cat > "$work/portal" <<'{DELIMITER}'
{PORTAL}{DELIMITER}
place "$work/portal" "$root{PORTAL_PATH}" 0644
cat > "$work/portals.conf" <<'{DELIMITER}'
{PORTALS_CONF}{DELIMITER}
place "$work/portals.conf" "$root{PORTALS_CONF_PATH}" 0644
stamp
"#,
        prelude = prelude(root, Some(hashes)),
        display = hashes.display,
        launcher = hashes.launcher,
        settle = settle("apt-daily.service apt-daily-upgrade.service"),
        portal_folder = folder_of(PORTAL_PATH),
    )
}

/// Asks Claude Desktop's repository alone for a newer Claude Desktop and downloads it, also
/// while Claude Desktop is open; installs it only while no session is: each holds a shared lock
/// on [`LOCK_PATH`] (`cm-desktop-session`), and one that opens while this installs waits for
/// it. Then records the check, keeping what the stamp says of our files. While Claude Desktop
/// is open it says [`PENDING`] instead and records nothing, and apt keeps the download.
pub(super) fn update(root: &str) -> String {
    format!(
        r#"# cm-desktop: update
set -eu
export DEBIAN_FRONTEND=noninteractive
umask 022
{prelude}make_lock
exec 9<"$root{LOCK_PATH}"
{settle}echo "{PHASE}network"
update -o Dir::Etc::sourcelist={LIST_NAME} -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0
size=$(apt-get -qq --print-uris install --only-upgrade -y --no-install-recommends claude-desktop | awk '{{ size += $3 }} END {{ printf "%d", size }}')
echo "{DOWNLOAD_SIZE}$size"
apt-get -o DPkg::Lock::Timeout=600 install --only-upgrade --download-only -y --no-install-recommends claude-desktop 9<&-
if ! flock -n -x 9 || desktop_runs; then
    echo "{PENDING}"
    echo "Claude Desktop is open; what was downloaded installs once it is closed"
    exit 0
fi
apt-get -o DPkg::Lock::Timeout=600 -o APT::Status-Fd=1 install --only-upgrade -y --no-install-recommends claude-desktop 9<&-
echo "{PHASE}files"
stamp
"#,
        prelude = prelude(root, None),
        settle = settle("apt-daily.service apt-daily-upgrade.service"),
    )
}

/// What both scripts share: where things go, apt's index update (which does not wait for
/// another apt holding the lists, so it tries a few times), the stamp, which keeps the hashes
/// of our files unless this run places them, the lock that the sessions hold, and whether a
/// Claude Desktop started other than by a session runs.
fn prelude(root: &str, files: Option<&Hashes>) -> String {
    let hashes = match files {
        Some(hashes) => format!(
            "printf 'display=%s\\nlauncher=%s\\nportal=%s\\n' {} {} {}",
            hashes.display, hashes.launcher, hashes.portal
        ),
        None => format!(
            "if [ -f \"$root{STATE_PATH}\" ]; then grep -v '^checked=' \"$root{STATE_PATH}\" || true; fi"
        ),
    };
    format!(
        r#"root={root}
update() {{
    tries=1
    until apt-get -o DPkg::Lock::Timeout=600 "$@" update; do
        [ "$tries" -lt 3 ] || return 1
        tries=$((tries + 1))
        sleep 10
    done
}}
stamp() {{
    install -d -m 0755 "$root{state_folder}"
    {{
        {hashes}
        printf 'checked=%s\n' "$(date +%s)"
    }} > "$root{STATE_PATH}.tmp"
    mv -f "$root{STATE_PATH}.tmp" "$root{STATE_PATH}"
}}
make_lock() {{
    install -d -m 0755 "$root{state_folder}"
    [ -f "$root{LOCK_PATH}" ] || : > "$root{LOCK_PATH}"
}}
# A Claude Desktop started other than by a session shows as its processes.
desktop_runs() {{
    pgrep -x {PROCESS_NAME} >/dev/null 2>&1
}}
"#,
        root = cm_guest::quote(root),
        state_folder = folder_of(STATE_PATH),
    )
}

pub(super) fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("/", |(folder, _)| folder)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
#[path = "script_tests.rs"]
mod tests;
