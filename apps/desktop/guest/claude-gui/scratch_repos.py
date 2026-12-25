"""Scratch git repositories for the tests of gitrepo.py, worktrees.py and files.py.

Loaded by those tests and never sent to Linux. Git runs here on folders made for one test, with a
made-up identity and no configuration but what the test gives it: nothing of this machine's is
read, and the repository the tests are run from is out of its reach. The locks `claude` puts on its
worktrees, and the /proc of a Linux that was started again since, are made up here too.
"""

import os
import subprocess
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
PARTS = ("history.py", "subagents.py", "branch.py", "gitrepo.py", "worktrees.py", "files.py", "notes.py", "mcpsources.py", "bridge.py")
KEY = "11111111-2222-4333-8444-555555555555"
PID, START = 4242, 54063
# The start of Linux that was cut short, the one that runs, and when that was.
STOPPED = "11111111-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
RUNNING = "22222222-bbbb-4bbb-8bbb-bbbbbbbbbbbb"
BOOTED = 1000000


SOURCE = ""
for part in PARTS:
    with open(os.path.join(HERE, part), encoding="utf-8") as source:
        SOURCE += source.read() + "\n"
# The app sends these files as one program; its name keeps `main()` from starting here.
PROGRAM = {"__name__": "combined"}
exec(compile(SOURCE, "combined", "exec"), PROGRAM)  # noqa: S102
# Anything a test forgets to point at its scratch folder fails instead of touching this machine.
PROGRAM.update(
    BASE=os.path.join(os.devnull, "cm"),
    MARKETPLACE=os.path.join(os.devnull, "marketplace"),
    NOTES_HOME=os.devnull,
)
# The real one asks git about the folder a bridge was started in: here, where the tests are run from.
START_CLAUDE_NOTE = PROGRAM["start_claude_note"]
PROGRAM["start_claude_note"] = lambda claude: None


def lock_reason(pid=PID, start=START, name="fix-login"):
    """The reason `claude --worktree <name>` gives the lock it puts on its worktree."""
    return f"claude session {name} (pid {pid} start {start})"


def stat_line(pid, start, name="claude"):
    """/proc/<pid>/stat as Linux writes it: the start is field 22."""
    return f"{pid} ({name}) S " + " ".join(["1"] * 18) + f" {start} 0 0\n"


class ScratchCase(unittest.TestCase):
    """A test with a folder of its own, where git knows nothing of this machine."""

    def setUp(self):
        handle = tempfile.TemporaryDirectory()
        self.addCleanup(handle.cleanup)
        # Git answers with real paths, and a Mac's temporary folder is reached through a link.
        self.scratch = os.path.realpath(handle.name)
        home = os.path.join(self.scratch, "home")
        self.config = os.path.join(home, ".claude")
        os.makedirs(self.config)
        # A hook hands its own repository on in variables like GIT_DIR: none of them comes along.
        environment = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
        environment.update(
            HOME=home,
            XDG_CONFIG_HOME=os.path.join(home, ".config"),
            CLAUDE_CONFIG_DIR=self.config,
            GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull,
            # Git never looks for a repository above the scratch folder.
            GIT_CEILING_DIRECTORIES=self.scratch,
            GIT_AUTHOR_NAME="Scratch",
            GIT_AUTHOR_EMAIL="scratch@example.invalid",
            GIT_COMMITTER_NAME="Scratch",
            GIT_COMMITTER_EMAIL="scratch@example.invalid",
        )
        patcher = mock.patch.dict(os.environ, environment, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def git(self, folder, *arguments):
        """The test's own git, for setting a scene and for looking at what became of it."""
        quiet = subprocess.DEVNULL
        run = subprocess.run(["git", "-C", folder, *arguments], stdin=quiet, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stderr)
        return run.stdout.strip()

    def write(self, folder, name, text="text\n"):
        path = os.path.join(folder, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as file:
            file.write(text)
        return path

    def commit(self, folder, name="notes.txt", text="text\n"):
        self.write(folder, name, text)
        self.git(folder, "add", "--", name)
        self.git(folder, "commit", "--quiet", "-m", f"Add {name}")

    def repository(self, name="repo"):
        """A repository with one commit on `main`."""
        root = os.path.join(self.scratch, name)
        os.makedirs(root)
        self.git(root, "init", "--quiet", "--initial-branch=main")
        self.commit(root, "README.md")
        return root

    def worktree(self, root, name, branch=None):
        """A worktree as `claude --worktree <name>` makes one."""
        path = os.path.join(root, ".claude", "worktrees", name)
        self.git(root, "worktree", "add", "--quiet", "-b", branch or f"worktree-{name}", path)
        return path

    def codexs_worktree(self, root, name="8f5e"):
        """A worktree as `codex --worktree` makes one for itself."""
        path = os.path.join(os.environ["HOME"], ".codex", "worktrees", name, os.path.basename(root))
        self.git(root, "worktree", "add", "--quiet", "--detach", path)
        return path

    def lock_of(self, path):
        """The reason of the lock git tells of on a worktree; None for one that is not locked."""
        for entry in PROGRAM["listed_worktrees"](path):
            if entry["worktree"] == path:
                return entry.get("locked")
        raise AssertionError(f"git lists no {path}")

    def session(self, folder, key=KEY, prompt="fix it", mtime=None):
        """A conversation the CLI saved for `folder`, as history.py finds one."""
        path = os.path.join(PROGRAM["project_folder"](folder), f"{key}.jsonl")
        record = '{"type":"user","uuid":"u1","parentUuid":null,"message":{"role":"user","content":"%s"}}\n'
        self.write(os.path.dirname(path), os.path.basename(path), record % prompt)
        if mtime:
            os.utime(path, (mtime, mtime))
        return path


class RestartedCase(ScratchCase):
    """A Linux that was stopped under its `claude`s and has started again: a /proc that tells so, and
    a folder for the bridge's notes, in the account's own home."""

    def setUp(self):
        super().setUp()
        self.proc = os.path.join(self.scratch, "proc")
        self.base = os.path.join(self.scratch, "home", ".cache", "cm")
        os.makedirs(self.base)
        patcher = mock.patch.dict(PROGRAM, {"BASE": self.base})
        patcher.start()
        self.addCleanup(patcher.stop)
        self.boot()

    def boot(self, name=RUNNING, slept=0):
        """What /proc tells of a start of Linux at BOOTED. After the computer slept, the clock is
        set forward, and what the kernel says of the start goes with it."""
        self.write(self.proc, "sys/kernel/random/boot_id", name + "\n")
        self.write(self.proc, "stat", f"cpu  5 0 5 90 0 0 0 0 0 0\nintr 7 0 1\nbtime {BOOTED + slept}\nprocesses 99\n")
        os.utime(self.proc, (BOOTED, BOOTED))

    def notes(self):
        return sorted(os.listdir(self.base))

    def note(self, root, claude=(PID, START), boot=STOPPED):
        """The name of the note made when a bridge in `root` hears from a `claude`, in that start of
        Linux; the one after it runs again."""
        before = self.notes()
        self.boot(boot)
        with mock.patch.object(os, "getcwd", lambda: root):
            PROGRAM["note_claude"](claude, self.proc)
        self.boot()
        [made] = set(self.notes()) - set(before)
        return made

    def hold(self, path, reason=lock_reason(), written=BOOTED - 100):
        """The lock a `claude` put on a worktree, by default before Linux started again."""
        self.git(path, "worktree", "lock", "--reason", reason, path)
        locked = self.git(path, "rev-parse", "--path-format=absolute", "--git-path", "locked")
        os.utime(locked, (written, written))
