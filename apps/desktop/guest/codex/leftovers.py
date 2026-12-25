"""The empty folders the official sandbox leaves in a project when its command is killed.

Sent after pictures.py, just before relay.py, as one program. While a command runs, the sandbox keeps
a mount on each of PLACEHOLDERS in the project and makes those that are missing; it removes them as
the command ends, but nobody does once the command was killed. Only an empty folder is ever removed
(`rmdir`), only one that came while a turn of this conversation ran or that the official record says
a sandbox made, and none a sandbox, of this conversation or another, still has its mount on: that
would take away its protection.
"""

import os
import stat
import threading
import time

PLACEHOLDERS = (".agents", ".aws", ".codex", ".git")
# The official record of the folders its sandboxes made: each under the numbers of the folder it is
# in and its own, with a file for every sandbox that used it, which says NOTED.
RECORD = f"/tmp/codex-bwrap-synthetic-mount-targets-{os.getuid()}"
NOTED = b"synthetic"
# A shared folder's times are by the computer's clock, the record's by this Linux's.
CLOCKS_APART_S = 5
# Between looks. A folder goes once two looks in a row found it free: a sandbox makes it a moment
# before it mounts on it.
TIDY_PAUSES_S = (0, 0.15, 0.25, 0.4, 0.6, 0.8, 0.8)
MAX_MOUNTS_BYTES = 4 * 1024 * 1024
# How long a look taken as the app asked for a turn holds for that turn's start.
LOOK_LASTS_S = 10


def identity(path):
    """Which folder stands at `path`: a new one made there later is another. None without one."""
    try:
        info = os.lstat(path)
    except (OSError, ValueError):
        # The latter for a name no folder can have.
        return None
    return info.st_dev, info.st_ino


def open_at_once(path, flags):
    return os.open(path, flags | os.O_NONBLOCK | os.O_NOFOLLOW)


def is_sandboxes(path, record):
    """Whether a sandbox made the folder that stands at `path`, by the official record. It is never
    cleared: a folder made after all it says is another that only got the same number."""
    try:
        above, found = os.lstat(os.path.dirname(path)), os.lstat(path)
        entry = os.path.join(record, f"object-{above.st_dev}-{above.st_ino}-{found.st_dev}-{found.st_ino}")
        for name in os.listdir(entry):
            # A command may write there too, such as a pipe that keeps its reader waiting for good.
            with open(os.path.join(entry, name), "rb", opener=open_at_once) as file:
                if not stat.S_ISREG(os.fstat(file.fileno()).st_mode):
                    continue
                is_noted = file.read(len(NOTED) + 1).strip() == NOTED
                if is_noted and found.st_mtime <= os.fstat(file.fileno()).st_mtime + CLOCKS_APART_S:
                    return True
    except OSError:
        pass
    return False


def mount_name(path):
    """A path as /proc/<pid>/mountinfo writes it."""
    name = os.fsencode(path)
    for character in (b"\\", b" ", b"\t", b"\n"):
        name = name.replace(character, b"\\%03o" % character[0])
    return name


def mounted(paths, proc="/proc"):
    """Those of `paths` that some process, whichever sandbox it is in, sees a mount on."""
    wanted = {mount_name(path): path for path in paths}
    found, seen = set(), set()
    for entry in os.listdir(proc):
        if not entry.isdigit():
            continue
        try:
            space = os.readlink(os.path.join(proc, entry, "ns", "mnt"))
        except OSError:
            space = None
        if space is not None:
            if space in seen:
                continue
            seen.add(space)
        try:
            with open(os.path.join(proc, entry, "mountinfo"), "rb") as file:
                mounts = file.read(MAX_MOUNTS_BYTES)
        except OSError:
            # It ended meanwhile, or is no process of this user's.
            continue
        for line in mounts.splitlines():
            fields = line.split(b" ", 5)
            if len(fields) > 5 and fields[4] in wanted:
                found.add(wanted[fields[4]])
    return found


class Leftovers:
    def __init__(self, folder, proc="/proc", record=RECORD):
        self.proc = proc
        self.record = record
        self.lock = threading.RLock()
        self.folder = os.path.realpath(folder)
        self.running = set()
        # By path: the folder that was there before a turn, and the one a sandbox left.
        self.own = {}
        self.left = {}
        self.looked_at = 0
        self.worker = None
        self.is_wanted = False
        self.look()

    def paths(self):
        return [os.path.join(self.folder, name) for name in PLACEHOLDERS]

    def enter(self, folder):
        """The conversation works in `folder` from now on."""
        if isinstance(folder, str) and os.path.isabs(folder):
            with self.lock:
                try:
                    self.folder = os.path.realpath(folder)
                except ValueError:
                    # No folder has such a name: the app-server says no to it.
                    return
                self.look()

    def look(self):
        """Before a turn: what is there now is the person's, but for what is already in `left` and
        what a sandbox made: one of another conversation, or of this one's before its relay came."""
        with self.lock:
            if self.running:
                return
            self.looked_at = time.monotonic()
            for path in self.paths():
                found = identity(path)
                if found is not None:
                    (self.left if is_sandboxes(path, self.record) else self.own)[path] = found

    def mark(self):
        """As a turn ends: what came since it began is a sandbox's, which never makes only some."""
        with self.lock:
            here = {path: identity(path) for path in self.paths()}
            if None not in here.values():
                self.left.update((path, found) for path, found in here.items() if found != self.own.get(path))

    def hear(self, message):
        """A turn of this conversation, or of an agent of its, that began or ended."""
        params = message.get("params")
        thread = params.get("threadId") if isinstance(params, dict) else None
        if not isinstance(thread, str):
            return
        with self.lock:
            if message.get("method") == "turn/started":
                # Its first command may already run: a look from before it was asked for is better.
                if time.monotonic() - self.looked_at > LOOK_LASTS_S:
                    self.look()
                self.running.add(thread)
            elif message.get("method") == "turn/completed":
                self.running.discard(thread)
                self.mark()

    def tidy(self):
        """Removes what turns left, on a thread of its own: a sandbox may take a moment to go."""
        with self.lock:
            if self.running:
                self.mark()
            self.is_wanted = True
            if self.worker is None:
                self.worker = threading.Thread(target=self.run, daemon=True)
                self.worker.start()

    def run(self):
        while True:
            with self.lock:
                if not self.is_wanted:
                    self.worker = None
                    return
                self.is_wanted = False
            free = {}
            for pause in TIDY_PAUSES_S:
                time.sleep(pause)
                try:
                    free = self.remove(free)
                except OSError:
                    break
                if free is None:
                    break

    def remove(self, free):
        """One look: removes what was free in the last one, `free`, too. Answers what is free now,
        None when nothing is left to remove."""
        with self.lock:
            self.left = {path: found for path, found in self.left.items() if identity(path) == found}
            if not self.left:
                return None
            used = mounted(self.left, self.proc)
            for path, found in list(self.left.items()):
                if path not in used and free.get(path) == found:
                    try:
                        os.rmdir(path)
                    except OSError:
                        # Something is in it: it is not the sandbox's.
                        self.own[path] = found
                    del self.left[path]
            return {path: found for path, found in self.left.items() if path not in used} if self.left else None

    def finish(self, timeout):
        """Waits for a removal under way."""
        worker = self.worker
        if worker is not None:
            worker.join(timeout)
