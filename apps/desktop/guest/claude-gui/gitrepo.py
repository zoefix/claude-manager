"""The folder's git repository and its working trees, as git itself tells of them.

Sent ahead of worktrees.py and files.py, between branch.py and bridge.py, as one program. The CLI has no flag,
command or plugin call that lists or removes worktrees; its documentation names git for that, so
this runs git: fixed arguments, never a shell, every run bounded in time and in what is read of it.
What git prints on its error stream is never read, and nothing is logged. The one file it writes is
the `.git` link of a worktree the CLI keeps, made relative so that git on a Windows computer can
follow it too.
"""

import collections
import contextlib
import os
import re
import selectors
import stat
import subprocess
import threading
import time

GIT = ("git", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null")
GIT_SETTINGS = {"GIT_OPTIONAL_LOCKS": "0", "GIT_TERMINAL_PROMPT": "0", "GIT_PAGER": "cat", "LC_ALL": "C"}
GIT_TIMEOUT_S = 5
MAX_GIT_OUTPUT = 1024 * 1024
MAX_PATH_CHARS = 4096
MAX_BRANCH_CHARS = 256
MAX_COUNT = 1000000
# Control characters, and what is left of bytes that were not UTF-8.
UNPRINTABLE = re.compile(r"[\x00-\x1f\x7f-\x9f\ud800-\udfff]")
# A branch name that is no pattern to `git rev-list --exclude`.
SIMPLE_BRANCH = re.compile(r"[A-Za-z0-9._/-]+")
SHORTSTAT = re.compile(rb"(\d{1,9}) (insertion|deletion)")
GIT_POINTER = re.compile(rb"gitdir: ([^\n]+)\n?")

Repository = collections.namedtuple("Repository", "top git_dir common root")
# The bridge's own git runs stand in worktrees too, and are no sign that anybody uses one.
running_gits = set()
# When the command this thread answers is due, so that git never runs past the app's wait.
git_deadline = threading.local()
# Set by a program that leaves the folder its tab was opened in, as Codex's relay does.
TAB_FOLDER = None


class NoGit(OSError):
    """git is not installed in this Linux."""


def tab_folder():
    """The folder the tab was opened in: what the app asks is meant from there."""
    return TAB_FOLDER or os.getcwd()


@contextlib.contextmanager
def bounded(seconds):
    """Every git run of this thread ends within `seconds` from now, in all; None leaves each run
    its own limit only."""
    git_deadline.at = None if seconds is None else time.monotonic() + seconds
    try:
        yield
    finally:
        git_deadline.at = None


def run_git(folder, arguments, timeout=GIT_TIMEOUT_S, is_detached=False, output_cap=None):
    """One git run in `folder`: its exit code, None when it had to be killed, and the start of
    what it printed, `output_cap` bytes at most (MAX_GIT_OUTPUT unless given). A detached run is a
    session of its own, which a closing channel leaves be."""
    cap = MAX_GIT_OUTPUT if output_cap is None else output_cap
    due = getattr(git_deadline, "at", None)
    if due is not None and due <= time.monotonic():
        return None, b""
    command = [*GIT, "-C", folder, *arguments]
    quiet = subprocess.DEVNULL
    try:
        process = subprocess.Popen(
            command,
            stdin=quiet,
            stdout=subprocess.PIPE,
            stderr=quiet,
            env={**os.environ, **GIT_SETTINGS},
            start_new_session=is_detached,
        )
    except FileNotFoundError:
        raise NoGit("git is not installed") from None
    running_gits.add(process.pid)
    deadline = min(time.monotonic() + timeout, float("inf") if due is None else due)
    kept = bytearray()
    try:
        with process.stdout as pipe, selectors.DefaultSelector() as ready:
            ready.register(pipe, selectors.EVENT_READ)
            while True:
                left = deadline - time.monotonic()
                if left <= 0 or not ready.select(left):
                    return None, bytes(kept)
                piece = os.read(pipe.fileno(), 65536)
                if not piece:
                    break
                kept += piece[: cap - len(kept)]
        return process.wait(max(deadline - time.monotonic(), 0.1)), bytes(kept)
    except subprocess.TimeoutExpired:
        return None, bytes(kept)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        running_gits.discard(process.pid)


def ask_git(folder, arguments):
    """What a git query printed, without its last newline, or None when git said no. One that had
    to be killed raises: nothing is known then."""
    code, printed = run_git(folder, arguments)
    if code is None:
        raise TimeoutError("git did not answer")
    return printed.decode("utf-8", "surrogateescape").rstrip("\n") if code == 0 else None


def is_plain_path(path):
    """A path fit for the wire and for git: absolute, normalised, bounded, all of it printable."""
    return (
        isinstance(path, str)
        and path.startswith("/")
        and not path.startswith("//")
        and len(path) <= MAX_PATH_CHARS
        and not UNPRINTABLE.search(path)
        and os.path.normpath(path) == path
    )


def as_branch(name):
    """A branch's name as the wire carries one, else None."""
    is_plain = isinstance(name, str) and 0 < len(name) <= MAX_BRANCH_CHARS and not UNPRINTABLE.search(name)
    return name if is_plain else None


def find_repository(folder):
    """The repository `folder` stands in: its working tree's top, its git dir, the common dir and
    the root, which is the main working tree. None when it stands in none."""
    asked = ["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"]
    printed = ask_git(folder, asked)
    lines = printed.split("\n") if printed is not None else []
    if len(lines) != 3 or os.path.basename(lines[2]) != ".git":
        return None
    found = Repository(*lines, os.path.dirname(lines[2]))
    if not all(is_plain_path(path) for path in found):
        raise ValueError("a path the wire cannot carry")
    return found


def is_ignored(root):
    """Whether git ignores what the CLI puts under .claude/worktrees/; None when it would not say."""
    code = run_git(root, ["check-ignore", "--quiet", "--", ".claude/worktrees/probe"])[0]
    return {0: True, 1: False}.get(code)


def listed_worktrees(root):
    """Every working tree git lists for the repository, the main one first, each as its fields."""
    code, printed = run_git(root, ["worktree", "list", "--porcelain", "-z"])
    if code != 0:
        raise ValueError("git lists no worktrees")
    entries = []
    # Every entry ends with an empty field, so what follows the last one was cut short.
    for entry in printed.split(b"\0\0")[:-1]:
        fields = (field.decode("utf-8", "surrogateescape").partition(" ") for field in entry.split(b"\0"))
        entries.append({key: value for key, _, value in fields})
    return entries


def entry_branch(entry):
    ref = entry.get("branch", "")
    return as_branch(ref[len("refs/heads/") :]) if ref.startswith("refs/heads/") else None


def managed_name(root, path):
    """The name of a worktree the CLI keeps: a path under <root>/.claude/worktrees/ where every
    folder from the root down to it is a real one, no link. None for any other."""
    base = os.path.join(root, ".claude", "worktrees") + "/"
    if not is_plain_path(path) or not path.startswith(base):
        return None
    name = path[len(base) :]
    step = root
    for part in (".claude", "worktrees", *name.split("/")):
        step = os.path.join(step, part)
        try:
            if not stat.S_ISDIR(os.lstat(step).st_mode):
                return None
        except OSError:
            return None
    return name


def git_count(folder, arguments):
    code, printed = run_git(folder, arguments)
    try:
        return min(int(printed[:20]), MAX_COUNT) if code == 0 else None
    except ValueError:
        return None


def work_state(path, branch, files=None):
    """(lines of `git status`, commits only this HEAD has) of a working tree; None for what git
    would not say. `files`: where its files are when they are not in it."""
    tree = [] if files is None else ["--work-tree", files]
    code, printed = run_git(path, [*tree, "status", "--porcelain=v1", "--untracked-files=normal"])
    changes = min(printed.count(b"\n"), MAX_COUNT) if code == 0 else None
    if branch is None:
        own = []
    elif SIMPLE_BRANCH.fullmatch(branch):
        own = ["--exclude=" + branch]
    else:
        return changes, None
    return changes, git_count(path, ["rev-list", "--count", "HEAD", "--not", *own, "--branches", "--remotes"])


def changed_lines(path):
    """(insertions, deletions) of a working tree's tracked files against its HEAD."""
    code, printed = run_git(path, ["diff", "--no-ext-diff", "--no-textconv", "--shortstat", "HEAD"])
    if code != 0:
        return None, None
    counts = {kind: min(int(number), MAX_COUNT) for number, kind in SHORTSTAT.findall(printed)}
    return counts.get(b"insertion", 0), counts.get(b"deletion", 0)


def pointed_git_dir(folder, root):
    """(the git folder a worktree's `.git` file names, what the file is) when it names exactly one
    folder in <root>/.git/worktrees/ by its absolute path; else None. `folder`: the worktree, open."""
    descriptor = os.open(".git", os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder)
    try:
        info = os.fstat(descriptor)
        text = os.read(descriptor, 2 * MAX_PATH_CHARS) if stat.S_ISREG(info.st_mode) else b""
    finally:
        os.close(descriptor)
    pointer = GIT_POINTER.fullmatch(text)
    target = os.fsdecode(pointer.group(1)) if pointer else ""
    base = os.path.join(root, ".git", "worktrees") + "/"
    rest = target[len(base) :]
    is_inside = target.startswith(base) and is_plain_path(target) and rest != ""
    return (target, info) if is_inside and "/" not in rest and ".." not in rest else None


def relink_worktree(root, path):
    """Has the `.git` file of one of the CLI's worktrees name its git folder relative to itself.
    Git in Linux writes the absolute path, `/mnt/cm-host/…` on Windows, where git cannot follow it;
    both follow a relative one. Only a plain file pointing into exactly <root>/.git/worktrees/ is
    rewritten, in one step, and nothing else is touched. True when it was rewritten."""
    if managed_name(root, path) is None:
        return False
    try:
        folder = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except OSError:
        return False
    temporary = f".git.cm-relink-{os.urandom(6).hex()}"
    has_temporary = False
    try:
        found = pointed_git_dir(folder, root)
        if found is None:
            return False
        target, info = found
        line = b"gitdir: " + os.fsencode(os.path.relpath(target, path)) + b"\n"
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
        mode = stat.S_IMODE(info.st_mode) | stat.S_IRUSR | stat.S_IWUSR
        descriptor = os.open(temporary, flags, mode, dir_fd=folder)
        has_temporary = True
        try:
            is_whole = os.write(descriptor, line) == len(line)
        finally:
            os.close(descriptor)
        # Whatever took the file's place meanwhile is left as it is.
        now = os.stat(".git", dir_fd=folder, follow_symlinks=False)
        if not is_whole or (now.st_dev, now.st_ino) != (info.st_dev, info.st_ino):
            return False
        os.rename(temporary, ".git", src_dir_fd=folder, dst_dir_fd=folder)
        has_temporary = False
        return True
    except OSError:
        return False
    finally:
        if has_temporary:
            with contextlib.suppress(OSError):
                os.unlink(temporary, dir_fd=folder)
        os.close(folder)
