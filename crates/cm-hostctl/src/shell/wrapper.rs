//! The shell around a detached command: it outlives the connection with the command and writes
//! the command's exit code to a file beside its log, which cm-hostctl no longer can once its
//! connection is over. Around a build it also holds the build slot (`build_slots::handover`)
//! until the command ends.

use std::path::Path;

use tokio::process::Command;

#[cfg(windows)]
use super::command::POWERSHELL_PRELUDE;
use super::command::{Priority, shell_command};

/// Signals reach the command as usual; the wrapper stays to record how it ended. Its own
/// stderr is set aside so a shell's "Terminated" notes stay out of the command's log. Its
/// standard input is the lock of the build slot, if any: only the wrapper keeps it open, so
/// that nothing the command leaves running holds the slot.
#[cfg(not(windows))]
const WRAPPER: &str = r#"out=$1; shift
trap ':' INT TERM HUP
exec 3>&2 2>/dev/null 9<&0 </dev/null
"$@" 2>&3 3>&- 9<&-
code=$?
umask 077
printf '%s\n' "$code" > "$out.tmp" && mv -f "$out.tmp" "$out"
exit "$code""#;

#[cfg(any(windows, test))]
const SCRIPT_VARIABLE: &str = "CM_HOSTCTL_SCRIPT";
#[cfg(any(windows, test))]
const EXIT_VARIABLE: &str = "CM_HOSTCTL_EXIT_FILE";
#[cfg(any(windows, test))]
const SLOT_VARIABLE: &str = "CM_HOSTCTL_SLOT_FILE";
#[cfg(any(windows, test))]
const ASKING_VARIABLE: &str = "CM_HOSTCTL_ASKING_FILE";

/// The command arrives in a variable, so it gets as long a command line as it would alone. A
/// build only runs with the lock of its slot, and once it has moved away the file that says
/// cm-hostctl has given it: a lock that is free because cm-hostctl is gone starts nothing, and
/// neither does one given so long ago that cm-hostctl took the file back.
#[cfg(any(windows, test))]
const POWERSHELL_WRAPPER: &str = r#"$script = $env:CM_HOSTCTL_SCRIPT
$out = $env:CM_HOSTCTL_EXIT_FILE
$slot = $env:CM_HOSTCTL_SLOT_FILE
$asking = $env:CM_HOSTCTL_ASKING_FILE
Remove-Item Env:CM_HOSTCTL_SCRIPT, Env:CM_HOSTCTL_EXIT_FILE, Env:CM_HOSTCTL_SLOT_FILE, Env:CM_HOSTCTL_ASKING_FILE -ErrorAction SilentlyContinue
if ($slot) {
    $lock = [System.IO.File]::Open($slot, 'Open', 'ReadWrite', 'ReadWrite, Delete')
    [System.IO.File]::WriteAllText($asking, '')
    $limit = [DateTime]::UtcNow.AddSeconds(60)
    $isHeld = $false
    while (-not $isHeld) {
        try {
            $lock.Lock(0, [long]::MaxValue)
            $isHeld = $true
        } catch {
            if ([DateTime]::UtcNow -gt $limit) { break }
            Start-Sleep -Milliseconds 20
        }
    }
    $isGiven = $false
    while ($isHeld -and -not $isGiven -and [System.IO.File]::Exists($asking)) {
        try {
            if ([System.IO.File]::ReadAllText($asking) -ne 'given') { break }
            [System.IO.File]::Move($asking, "$asking.taken")
            $isGiven = $true
        } catch { Start-Sleep -Milliseconds 20 }
    }
    if (-not $isGiven) {
        'This build was not given its build slot and was not started.'
        exit 1
    }
    try { [System.IO.File]::Delete("$asking.taken") } catch {}
}
$powershell = [System.Diagnostics.Process]::GetCurrentProcess().MainModule.FileName
$encoded = [Convert]::ToBase64String([System.Text.Encoding]::Unicode.GetBytes($script))
& $powershell -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand $encoded
$code = $LASTEXITCODE
[System.IO.File]::WriteAllText("$out.tmp", "$code`n")
Move-Item -LiteralPath "$out.tmp" -Destination $out -Force
exit $code"#;

/// `script` in the shell commands run in, with its exit code going to `exit_file`.
#[cfg(not(windows))]
pub(crate) fn detached_command(
    script: &str,
    env: &[(String, String)],
    priority: Priority,
    exit_file: &Path,
) -> Command {
    let shell = shell_command(script, Priority::Normal);
    let shell = shell.as_std();
    let mut arguments = vec!["-c".into(), WRAPPER.into(), "cm-detached".into()];
    arguments.push(exit_file.as_os_str().to_owned());
    arguments.push(shell.get_program().to_owned());
    arguments.extend(shell.get_args().map(ToOwned::to_owned));
    let mut command = super::command::at_priority("/bin/sh".into(), arguments, priority);
    command.envs(env.iter().map(|(name, value)| (name, value)));
    command
}

/// Has the wrapper hold the build slot: how it takes over the lock is told in
/// `Slot::hand_over`.
#[cfg(windows)]
pub(crate) fn hold_slot(command: &mut Command, lock: &Path, asking: &Path) {
    command
        .env(SLOT_VARIABLE, lock)
        .env(ASKING_VARIABLE, asking);
}

#[cfg(windows)]
pub(crate) fn detached_command(
    script: &str,
    env: &[(String, String)],
    priority: Priority,
    exit_file: &Path,
) -> Command {
    let mut command = shell_command(POWERSHELL_WRAPPER, priority);
    command
        .envs(env.iter().map(|(name, value)| (name, value)))
        .env(SCRIPT_VARIABLE, format!("{POWERSHELL_PRELUDE}\n{script}"))
        .env(EXIT_VARIABLE, exit_file);
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_slots::GIVEN;

    /// Nothing here runs it but Windows.
    #[test]
    fn the_powershell_wrapper_reads_what_cm_hostctl_gives_it() {
        for name in [
            SCRIPT_VARIABLE,
            EXIT_VARIABLE,
            SLOT_VARIABLE,
            ASKING_VARIABLE,
        ] {
            assert!(POWERSHELL_WRAPPER.contains(&format!("= $env:{name}\n")));
            // The command does not see them.
            assert!(POWERSHELL_WRAPPER.contains(&format!("Env:{name}")));
        }
        assert!(POWERSHELL_WRAPPER.contains(&format!("ReadAllText($asking) -ne '{GIVEN}'")));
    }
}
