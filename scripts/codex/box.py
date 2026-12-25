"""The box the official program runs in (bubblewrap): no network, a home folder that is thrown away
afterwards, and no sight of the real one."""

from pathlib import Path
import subprocess

HOME = "/home/lab"
CODEX = "/opt/codex"
WORK = f"{HOME}/work"
# The program tells what the computer is called, and a sample keeps it.
NAME = "linux"
# What this machine has set up for its own Codex is not to count.
MACHINE_SETTINGS = "/etc/codex"


def words(package, home, *command, binds=(), env=None):
    """The command line that runs `command` in the box. `package` is an unpacked package, `home` a
    folder for the program to call home, and `binds` are more options of bubblewrap."""
    box = ["bwrap", "--unshare-all", "--hostname", NAME, "--die-with-parent", "--clearenv"]
    box += ["--ro-bind", "/usr", "/usr"]
    for name in ("bin", "lib", "lib64", "sbin"):
        if Path("/usr", name).exists():
            box += ["--symlink", f"usr/{name}", f"/{name}"]
    box += ["--overlay-src", "/etc", "--tmp-overlay", "/etc"]
    box += ["--tmpfs", MACHINE_SETTINGS] if Path(MACHINE_SETTINGS).exists() else []
    box += ["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--bind", str(home), HOME]
    box += ["--ro-bind", str(package), CODEX, *binds]
    settings = {
        "HOME": HOME,
        "CODEX_HOME": f"{HOME}/.codex",
        "PATH": f"{CODEX}/bin:{CODEX}/codex-path:/usr/bin:/bin",
        "LANG": "C.UTF-8",
        "TERM": "dumb",
        **(env or {}),
    }
    for name, value in settings.items():
        box += ["--setenv", name, value]
    return [*box, "--chdir", WORK, *command]


def run(package, home, *command, timeout=60, **options):
    Path(home, "work").mkdir(parents=True, exist_ok=True)
    line = words(package, home, *command, **options)
    return subprocess.run(line, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=timeout)
