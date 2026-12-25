"""The git worktree a Codex conversation works in: made or opened before the conversation begins, and
held for as long as its relay runs.

Sent just before relay.py, as one program. The app-server makes no such worktree, so the relay does
as `claude --worktree` does: at <root>/.claude/worktrees/<name>, on the branch worktree-<name>. What
../claude-gui/worktrees.py lists, removes and locks is then the same for whoever works in it. The
app-server runs the commands of every conversation, and those only now and then: nothing in Linux
would tell that a conversation is in a worktree. So its relay stands in it, which any look at /proc
finds, and locks it as `claude` does, which another account's Linux sees.
"""

import contextlib
import os
import random
import re
import signal
import stat
import subprocess
import tempfile
import threading

WORKTREE_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}")
QUALITIES = (
    *("amber", "brave", "bright", "calm", "clear", "crisp", "early", "fresh", "gentle", "golden", "keen", "kind"),
    *("light", "lively", "merry", "mild", "neat", "quiet", "silver", "steady", "sunny", "swift", "tidy", "warm"),
)
THINGS = (
    *("acorn", "anchor", "aspen", "beacon", "birch", "breeze", "brook", "cedar", "comet", "coral", "ember", "falcon"),
    *("fern", "finch", "forest", "harbor", "heron", "island", "lantern", "maple", "meadow", "otter", "river", "willow"),
)
MAX_NAMES_TRIED = 40
# Where git keeps no note of the remote's default branch, as in a repository nobody cloned.
USUAL_DEFAULTS = ("main", "master")
# A big repository on a slow shared folder takes minutes. This only keeps a git that hangs from
# holding the conversation for good.
ADD_TIMEOUT_S = 15 * 60
# Told to stop, git takes away what it had made.
STOP_TIMEOUT_S = 10
MAX_SAID_BYTES = 4096
MAX_SAID_CHARS = 300


class NoWorktree(Exception):
    """Why a conversation cannot begin in its worktree: `kind` is one of the app's words, `said`
    what git had to say, for the person alone."""

    def __init__(self, kind, said=None):
        super().__init__(kind)
        self.kind = kind
        self.said = said


def is_worktree_name(name):
    """A name the app takes too (`chat/launch.rs`): one folder, and a branch git allows."""
    is_shaped = isinstance(name, str) and WORKTREE_NAME.fullmatch(name) is not None
    return is_shaped and ".." not in name and not name.endswith((".", ".lock"))


def has_branch(root, branch):
    code = run_git(root, ["show-ref", "--verify", "--quiet", "refs/heads/" + branch])[0]
    if code is None:
        raise TimeoutError("git did not answer")
    return code == 0


def free_name(root):
    """A name no worktree and no branch has yet."""
    for count in range(MAX_NAMES_TRIED):
        name = f"{random.choice(QUALITIES)}-{random.choice(THINGS)}"
        if count >= MAX_NAMES_TRIED // 2:
            name += f"-{random.randrange(10, 1000)}"
        if not os.path.lexists(root + MANAGED + name) and not has_branch(root, "worktree-" + name):
            return name
    raise NoWorktree("taken")


def commit_of(folder, revision):
    return ask_git(folder, ["rev-parse", "--verify", "--quiet", revision + "^{commit}"])


def remote_default(folder):
    """(the remote's default branch, its commit) as this repository last saw them: nothing is
    fetched. Nones where it knows of none."""
    told = ask_git(folder, ["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
    named = REMOTE_BRANCH.fullmatch(told or "")
    for branch in ((named.group(1),) if named else ()) + USUAL_DEFAULTS:
        commit = commit_of(folder, "refs/remotes/origin/" + branch)
        if commit is not None:
            return branch, commit
    return None, None


def make_way(root):
    """The folder the worktrees are in, made when it is missing. One reached through a link is no
    place for them: the app would not know them again."""
    folder = root
    for part in (".claude", "worktrees"):
        folder = os.path.join(folder, part)
        with contextlib.suppress(FileExistsError):
            os.mkdir(folder)
        if not stat.S_ISDIR(os.lstat(folder).st_mode):
            raise NoWorktree("failed", f"{part} is not a plain folder")


def is_taken(path):
    """Whether anything but an empty folder is at `path`: git makes no worktree over it."""
    try:
        with os.scandir(path) as entries:
            return next(entries, None) is not None
    except OSError:
        return os.path.lexists(path)


def last_words(said):
    """What git said went wrong, in one line; None when it said nothing."""
    lines = [UNPRINTABLE.sub(" ", line).strip() for line in said.decode("utf-8", "replace").splitlines()]
    told = [line for line in lines if line.startswith(("fatal:", "error:"))] or [line for line in lines if line]
    return told[-1][:MAX_SAID_CHARS] if told else None


class OwnTree:
    def __init__(self, folder):
        # The tab's: what the app asks is meant from there, wherever the conversation works.
        self.folder = folder
        self.relay = (os.getpid(), process_start(os.getpid()))
        # The worktree the relay stands in, if it does.
        self.repository = self.path = self.name = None
        # Held while git works on that worktree or on its lock.
        self.working = threading.RLock()
        self.adding = None
        self.is_over = False

    def open(self, wanted):
        """Has the relay stand in the worktree a conversation is to begin in, made now unless git
        lists it already. What the app hears of it."""
        with self.working:
            if self.is_over:
                raise NoWorktree("failed")
            try:
                return self.open_or_make(wanted)
            except NoGit:
                raise NoWorktree("no_git") from None
            except TimeoutError:
                raise NoWorktree("slow") from None
            except (OSError, ValueError) as error:
                raise NoWorktree("failed", getattr(error, "strerror", None)) from None

    def open_or_make(self, wanted):
        repository = find_repository(self.folder)
        if repository is None:
            raise NoWorktree("not_repository")
        name = wanted.get("name")
        if name is None:
            name = free_name(repository.root)
        elif not is_worktree_name(name):
            raise NoWorktree("name")
        path = repository.root + MANAGED + name
        entry = listed_entry(repository, path)
        is_there = entry is not None and managed_name(repository.root, path) is not None
        told = {"type": "worktree_opened", "path": path, "name": name}
        if is_there and not self.was_cut_short(repository, path, entry):
            self.stand_in(repository, name, path)
            with contextlib.suppress(OSError, ValueError):
                self.hold()
            return {**told, "change": "opened", "branch": entry_branch(entry), "base": None, "defaultBranch": None}
        if wanted.get("isExisting") is True:
            raise NoWorktree("gone")
        default = self.make(repository, name, path, wanted.get("base") != "head")
        self.stand_in(repository, name, path)
        base = "head" if default is None else "fresh"
        return {**told, "change": "created", "branch": "worktree-" + name, "base": base, "defaultBranch": as_branch(default)}

    def make(self, repository, name, path, is_fresh):
        """Makes the worktree, locked from its first moment on. Answers the remote's default branch
        when it began there, None when it began where the tab's folder is."""
        root, branch = repository.root, "worktree-" + name
        default, commit = remote_default(self.folder) if is_fresh else (None, None)
        commit = commit or commit_of(self.folder, "HEAD")
        if commit is None:
            raise NoWorktree("no_commits")
        make_way(root)
        self.forget_missing(repository, path)
        if is_taken(path):
            raise NoWorktree("taken")
        had_branch = has_branch(root, branch)
        # One left behind by a worktree that is gone is begun anew, unless commits would be lost.
        if had_branch and self.is_needed(root, branch):
            raise NoWorktree("branch")
        lock = ["--lock", "--reason", self.reason(name)] if self.note(repository) else []
        code, said = self.add(root, [*lock, "-B" if had_branch else "-b", branch, "--", path, commit])
        if code != 0:
            self.unmake(repository, path, None if had_branch else branch)
            raise NoWorktree("slow" if code is None else "failed", last_words(said))
        relink_worktree(root, path)
        return default

    def was_cut_short(self, repository, path, entry):
        """Whether git never finished this worktree, because Linux was stopped under it. Its files are
        not all there and nobody worked in it: it is taken away, to be made anew."""
        if lock_owner(entry.get("locked")) is None or written_at(path, repository.common, "index") is not None:
            return False
        entry = self.unlock_left(repository, path, entry)
        if entry is not None and "locked" in entry:
            # Another conversation is making it at this moment.
            raise NoWorktree("taken")
        self.take_away(repository, path)
        return True

    def is_needed(self, root, branch):
        """Whether a branch is out in some worktree, or has commits no other has."""
        if any(entry_branch(entry) == branch for entry in listed_worktrees(root)):
            return True
        others = ["--not", "--exclude=" + branch, "--branches", "--remotes", "--tags"]
        return git_count(root, ["rev-list", "--count", "refs/heads/" + branch, *others]) != 0

    def forget_missing(self, repository, path):
        """Has git forget a worktree of this name whose folder was deleted by other means."""
        entry = next((entry for entry in listed_worktrees(repository.root) if entry.get("worktree") == path), None)
        if entry is None or os.path.lexists(path):
            return
        if "locked" in entry:
            entry = self.unlock_left(repository, path, entry)
        if entry is None or "locked" in entry:
            raise NoWorktree("taken")
        run_git(repository.root, ["worktree", "remove", "--force", "--", path], is_detached=True)

    def add(self, root, arguments):
        """`git worktree add`: (its exit code, None for one that took too long; what it said)."""
        quiet = subprocess.DEVNULL
        command = [*GIT, "-C", root, "worktree", "add", "--quiet", *arguments]
        with tempfile.TemporaryFile() as said:
            process = subprocess.Popen(
                command, stdin=quiet, stdout=quiet, stderr=said, env={**os.environ, **GIT_SETTINGS}, start_new_session=True
            )
            running_gits.add(process.pid)
            self.adding = process
            try:
                if self.is_over:
                    self.stop_adding()
                code = process.wait(ADD_TIMEOUT_S)
            except subprocess.TimeoutExpired:
                self.stop_adding()
                try:
                    process.wait(STOP_TIMEOUT_S)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()
                code = None
            finally:
                self.adding = None
                running_gits.discard(process.pid)
            said.seek(max(0, said.seek(0, os.SEEK_END) - MAX_SAID_BYTES))
            return code, said.read()

    def stop_adding(self):
        """Its checkout is a git of its own: both hear of it."""
        process = self.adding
        if process is not None:
            with contextlib.suppress(OSError):
                os.killpg(process.pid, signal.SIGTERM)

    def unmake(self, repository, path, branch):
        """Takes away what a git that failed, or was cut short, left of this relay's own worktree."""
        with contextlib.suppress(OSError, ValueError):
            entry = listed_entry(repository, path)
            if entry is not None and is_held_by(entry.get("locked"), self.relay):
                self.take_away(repository, path)
        if branch is not None:
            # Git keeps one that is out in a worktree: another's, made at the same moment.
            run_git(repository.root, ["branch", "-D", "--", branch], is_detached=True)

    def take_away(self, repository, path):
        aside = set_aside(repository, path)
        run_git(repository.root, ["worktree", "remove", "--force", "--force", "--", path], is_detached=True)
        if aside is not None:
            clear_away([aside])

    def follow(self, cwd):
        """The app-server says where the conversation works. False when no such folder is there."""
        if not os.path.isdir(cwd):
            return False
        at = cwd.rfind(MANAGED)
        name = cwd[at + len(MANAGED) :].split("/")[0]
        path = cwd[:at] + MANAGED + name
        # A tab opened in a worktree itself holds it no more than `claude` there would.
        is_tabs = is_inside(os.path.realpath(self.folder), os.path.realpath(path))
        if at > 0 and path != self.path and not is_tabs and managed_name(cwd[:at], path) is not None:
            threading.Thread(target=self.enter, args=(name, path), daemon=True).start()
        return True

    def enter(self, name, path):
        """Goes to the worktree of a conversation that is taken up."""
        with self.working, contextlib.suppress(OSError, ValueError):
            repository = find_repository(path)
            is_one = repository is not None and repository.top == path and managed_name(repository.root, path) == name
            if is_one and not self.is_over:
                self.leave()
                self.stand_in(repository, name, path)
                self.hold()

    def stand_in(self, repository, name, path):
        os.chdir(path)
        self.repository, self.name, self.path = repository, name, path

    def reason(self, name):
        return f"codex session {name} (pid {self.relay[0]} start {self.relay[1]})"

    def note(self, repository):
        """Notes the relay as every `claude` is noted, so that a lock it leaves when Linux is stopped
        under it can be told from others'. False when it cannot be, and then nothing is locked."""
        if None in self.relay:
            return False
        with contextlib.suppress(OSError):
            os.makedirs(BASE, mode=0o700, exist_ok=True)
        note_claude(self.relay)
        key = repository_key(repository.common)
        return any((note.claude, note.repository) == (self.relay, key) for note in claude_notes())

    def hold(self):
        """Locks the worktree in the relay's name, unless whoever has it locked still runs."""
        repository, path = self.repository, self.path
        if not self.note(repository):
            return
        entry = listed_entry(repository, path)
        if entry is not None and "locked" in entry:
            entry = self.unlock_left(repository, path, entry)
        if entry is not None and "locked" not in entry:
            lock = ["worktree", "lock", "--reason", self.reason(self.name), "--", path]
            run_git(repository.root, lock, is_detached=True)

    def hold_again(self):
        """As a turn begins: whoever had the worktree locked may have left it."""
        path = self.path
        if path is not None and written_at(path, self.repository.common, "locked") is None:
            threading.Thread(target=self.hold_if_there, args=(path,), daemon=True).start()

    def hold_if_there(self, path):
        with self.working, contextlib.suppress(OSError, ValueError):
            if self.path == path and not self.is_over:
                self.hold()

    def unlock_left(self, repository, path, entry, proc="/proc"):
        """Takes off a lock that keeps nobody out: the app's own for git on Windows, and one whose
        owner, of this Linux, is gone. Git's entry as it then is, None when it lists none."""
        reason = entry.get("locked")
        owner, key = lock_owner(reason), repository_key(repository.common)
        if owner is not None and process_start(owner[0], proc) != owner[1]:
            boot = boot_id(proc)
            if any((note.claude, note.repository, note.boot) == (owner, key, boot) for note in claude_notes()):
                return take_off_lock(repository, path, reason)
            return take_off_earlier_lock(repository, path, entry, earlier_claudes(repository.common, proc), proc)
        return take_off_lock(repository, path, reason) if is_kept(entry) else entry

    def leave(self):
        """Steps out of the worktree and takes its own lock off."""
        with self.working:
            repository, name, path = self.repository, self.name, self.path
            if path is None:
                return
            self.repository = self.name = self.path = None
            try:
                os.chdir(self.folder)
            except OSError:
                os.chdir("/")
            entry = listed_entry(repository, path)
            if entry is not None and is_held_by(entry.get("locked"), self.relay):
                entry = take_off_lock(repository, path, entry["locked"])
            if entry is not None:
                keep_locked(repository, path, name, entry)

    def end(self, timeout):
        """The conversation is over: whatever git is doing for it ends, and the worktree is let go."""
        self.is_over = True
        self.stop_adding()
        if self.working.acquire(timeout=timeout):
            try:
                self.leave()
            finally:
                self.working.release()
