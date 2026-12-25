"""Handling the background server that `codex` starts by itself."""
import os
import signal
import subprocess
import time

from .client import PATIENCE
from .processes import codex
from .scene import CODEX_HOME


def run(*words):
    """`codex …`: exit code and what it printed, on one line."""
    done = subprocess.run(["codex", *words], capture_output=True, text=True, timeout=PATIENCE)
    return f"exit {done.returncode}: " + (done.stdout.strip() or done.stderr.strip()).replace("\n", " ")


def running():
    """What runs besides the terminal: `server`, `updater`, with the program's folder shortened."""
    found = []
    for line in codex().values():
        if "pid-update-loop" in line:
            found.append("updater")
        elif "--listen" in line:
            found.append("server: " + line.replace(CODEX_HOME, "$CODEX_HOME"))
    return sorted(found)


def sweep():
    """Ends every background process, the updater too (`daemon stop` leaves that one running)."""
    for pid, line in codex().items():
        if "app-server" in line:
            os.kill(pid, signal.SIGKILL)
    time.sleep(0.3)
