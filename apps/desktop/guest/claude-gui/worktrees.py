"""The worktrees the CLI keeps for the folder's repository, for the chat view's switch and list.

Sent after gitrepo.py, between branch.py and bridge.py, as one program; it uses gitrepo.py's git
and history.py's session helpers. Reading is all most of it does. The commands that change
something are narrow: only a worktree under <root>/.claude/worktrees/ that git itself lists is ever
removed, locked or unlocked; it is unlocked only of the lock the tab's own `claude` left behind, of
one a `claude` of this account left when its whole Linux was stopped, or of KEEP_REASON's, and
locked only with KEEP_REASON, on a Windows shared folder, when it holds no lock and is on the CLI's
own branch for it. Only one fixed line is ever added to the repository's own exclude file, and only
the `.git` link of such a worktree is made relative (gitrepo.py's `relink_worktree`). A removal
first renames what the worktree holds into a folder of its own beside it,
<root>/.claude/worktrees/.cm-removing-*, which is deleted after git is done; only such folders are
ever deleted that way. What tells this account's `claude`s from others are notes in its own home, in
bridge.py's BASE, and never in the shared folder.
"""

import collections
import contextlib
import hashlib
import itertools
import os
import re
import stat
import subprocess
import threading
import time

# Git cut short leaves a worktree half deleted that it no longer lists: this only keeps a git
# that hangs from holding its lane for good.
REMOVAL_TIMEOUT_S = 15 * 60
# A slow shared folder deletes some 20 files a second, minutes for a big worktree, while a rename
# is quick: git gets the worktree with only its `.git` left, and what was moved aside is deleted
# after the answer, by a process of its own.
ASIDE_PREFIX = ".cm-removing-"
# What could not be put back after a removal that failed: no removal ever deletes it.
KEPT_PREFIX = ".cm-not-removed-"
# Set aside this long ago, a folder is one whose deleting the VM stopped before it was done.
ASIDE_STALE_S = 600
MAX_SET_ASIDE = 100000
MAX_STALE_ASIDE = 20
DIRECTORY = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
# Git on Windows cannot follow the Linux path git here keeps for a worktree on a Windows shared
# folder, so it takes the worktree for gone, and `git worktree prune` or `git gc` there would
# forget it. Git forgets no locked worktree: one nobody holds wears this lock.
WINDOWS_SHARES = "/mnt/cm-host/"
KEEP_REASON = "kept by Claude Manager so that git on Windows does not prune it"
# A worktree whose HEAD was written this recently may be one the CLI is still setting up.
KEEP_AFTER_S = 120
# Where the CLI keeps them, below the repository.
MANAGED = "/.claude/worktrees/"
# Where `codex --worktree` keeps its own, below the home folder and each below an id: they are
# listed, and left to it.
CODEX_OWN = "/.codex/worktrees/"
MAX_WORKTREES = 50
MAX_PROCESSES = 4096
MAX_ANCESTORS = 8
MAX_NAMES_SCANNED = 2000
MAX_SESSIONS_TRIED = 20
DETAIL_BUDGET_S = 12
# A tab's `claude` is hung up just before its worktree is removed: the time it gets to go.
SETTLE_S = 0.7
RECHECK_S = 0.2
GONE_TIMEOUT_S = 10
# Each lane runs two at a time: what tells a tab where it is never waits behind git counting
# what worktrees hold on a slow shared folder, and a removal or a release waits behind neither.
MAX_WORKTREE_RUNS = 2
# A tab asks three things at once when it opens, so those past the two that run wait their turn.
MAX_WORKTREE_QUEUE = 8
QUEUE_TIMEOUT_S = 10
# Below the 30 seconds the app waits for an answer: past this git is cut short, so a slow folder
# answers with what could be read instead of with nothing.
COMMAND_BUDGET_S = 25
LANES = ("quick", "detail", "change")
IGNORE_LINE = b"/.claude/worktrees/\n"
COMMIT_ID = re.compile(r"[0-9a-f]{4,40}")
REMOTE_BRANCH = re.compile(r"(?:remotes/)?origin/(.+)")
MAX_STAT_BYTES = 4096
MAX_LOCK_BYTES = 4096
START_TICKS = re.compile(rb"[0-9]{1,20}")
# How `claude` ends the reason of the lock it puts on its worktree, or on a subagent's.
LOCK_OWNER = re.compile(r"\(pid ([1-9][0-9]{0,9}) start ([0-9]{1,20})\)\Z")
# The lock does not say in which account's Linux that was. So every `claude` a bridge hears from is
# noted in BASE, as an empty file whose name tells the start of Linux, the pid, its start and the
# repository: a Linux stopped by force leaves no note half written.
BOOT_ID = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")
CLAUDE_NOTE = re.compile("claude-(" + BOOT_ID.pattern + r")-([1-9][0-9]{0,9})-([0-9]{1,20})-([0-9a-f]{24})")
MAX_CLAUDE_NOTES = 256
BOOT_TIME = re.compile(rb"^btime ([0-9]{1,12})$", re.MULTILINE)
MAX_KERNEL_STAT_BYTES = 64 * 1024

ClaudeNote = collections.namedtuple("ClaudeNote", "path boot claude repository")
worktree_slots = {lane: threading.BoundedSemaphore(MAX_WORKTREE_RUNS) for lane in LANES}
worktree_queue = {lane: threading.BoundedSemaphore(MAX_WORKTREE_RUNS + MAX_WORKTREE_QUEUE) for lane in LANES}
# The threads that remove or release a worktree, those that are done among them.
worktree_changes = []


def repo_info(folder):
    """What the worktree switch needs to know of the tab's folder."""
    answer = {
        "type": "repo_info",
        "state": "not_repository",
        "root": None,
        "branch": None,
        "head": None,
        "defaultBranch": None,
        "isIgnored": None,
    }
    try:
        repository = find_repository(folder)
    except NoGit:
        return {**answer, "state": "no_git"}
    if repository is None:
        return answer
    has_commits = ask_git(folder, ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]) is not None
    head = ask_git(folder, ["rev-parse", "--short", "HEAD"]) if has_commits else None
    remote = ask_git(folder, ["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
    default = REMOTE_BRANCH.fullmatch(remote or "")
    return {
        **answer,
        "state": "ready" if has_commits else "no_commits",
        "root": repository.root,
        "branch": as_branch(ask_git(folder, ["symbolic-ref", "--quiet", "--short", "HEAD"])),
        "head": head if head and COMMIT_ID.fullmatch(head) else None,
        "defaultBranch": as_branch(default.group(1)) if default else None,
        "isIgnored": is_ignored(repository.root),
    }


def working_directories(proc):
    """Where each process this user can ask about stands, but the bridge's own git and what Codex only
    keeps ready: one look at /proc."""
    found = set()
    try:
        with os.scandir(proc) as entries:
            for entry in itertools.islice(entries, MAX_PROCESSES):
                if entry.name.isdigit() and int(entry.name) not in running_gits:
                    try:
                        folder = os.readlink(os.path.join(proc, entry.name, "cwd"))
                    except OSError:
                        continue
                    is_in_one = MANAGED in folder or CODEX_OWN in folder
                    if not is_in_one or not is_kept_ready_by_codex(entry.name, proc):
                        found.add(folder)
    except OSError:
        pass
    return found


def is_kept_ready_by_codex(pid, proc):
    """Whether a process is an MCP server of a Codex conversation, or belongs to one. Codex's shared
    server has them stand in the conversation's folder for long after everybody has left it. They are
    in that server's own session, while every command it runs has one of its own; and whoever has a
    conversation open is in its worktree too."""
    try:
        parent, session = parent_and_session(pid, proc)
        for _ in range(MAX_ANCESTORS):
            above, its_session = parent_and_session(parent, proc)
            if its_session != session:
                return False
            line = read_proc(proc, os.path.join(parent, "cmdline")).split(b"\0")
            if os.path.basename(line[0]) == b"codex" and b"app-server" in line[1:]:
                return True
            parent = above
    except (OSError, ValueError, IndexError):
        pass
    return False


def parent_and_session(pid, proc):
    """Fields 4 and 6 of /proc/<pid>/stat."""
    text = read_proc(proc, os.path.join(pid, "stat"))
    fields = text[text.rindex(b")") + 1 :].split()
    return str(int(fields[1])), int(fields[3])


def is_occupied(path, standing):
    real = os.path.realpath(path)
    return any(folder == real or folder.startswith(real + "/") for folder in standing)


def written_at(path, common, name):
    """When a file git keeps about a worktree was last written, in seconds; None when that cannot
    be told."""
    try:
        descriptor = os.open(os.path.join(path, ".git"), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            is_file = stat.S_ISREG(os.fstat(descriptor).st_mode)
            pointer = GIT_POINTER.fullmatch(os.read(descriptor, 2 * MAX_PATH_CHARS)) if is_file else None
        finally:
            os.close(descriptor)
        if not pointer:
            return None
        git_dir = os.path.realpath(os.path.join(path, os.fsdecode(pointer.group(1))))
        # The worktree's own file names this folder, so it is believed only inside the repository.
        if os.path.dirname(git_dir) != os.path.realpath(os.path.join(common, "worktrees")):
            return None
        return os.lstat(os.path.join(git_dir, name)).st_mtime
    except (OSError, ValueError):
        return None


def head_time(path, common):
    """When a worktree's HEAD was last written, in ms: all that tells of one nobody talked in."""
    written = written_at(path, common, "HEAD")
    return None if written is None else int(written * 1000)


def last_activity(path, common):
    """(the newest conversation a worktree holds, when it was last written); with none, when its
    HEAD was last written."""
    folder = project_folder(path)
    found = []
    try:
        with os.scandir(folder) as entries:
            for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
                key = entry.name[:-6]
                is_session = entry.name.endswith(".jsonl") and SESSION_ID.fullmatch(key)
                if is_session and entry.is_file(follow_symlinks=False):
                    found.append((entry.stat(follow_symlinks=False).st_mtime, key))
    except OSError:
        pass
    for _, key in sorted(found, reverse=True)[:MAX_SESSIONS_TRIED]:
        try:
            summary = summarize(folder, key)
        except (OSError, ValueError):
            continue
        if summary:
            return key, summary["updatedAt"]
    return None, head_time(path, common)


def codexs_name(path):
    """The id of a worktree that `codex --worktree` made for itself; None for any other."""
    base = os.path.expanduser("~") + CODEX_OWN
    is_one = is_plain_path(path) and path.startswith(base) and os.path.isdir(path)
    return path[len(base) :].split("/")[0] if is_one else None


def shown_worktrees(repository, entries):
    """(git's entry, its name, whether it is Codex's own) for each row of the list, the CLI's first.
    The one the folder itself stands in is none."""
    own = os.path.realpath(repository.top)
    there = [entry for entry in entries if "bare" not in entry and "prunable" not in entry]
    clis = [(entry, managed_name(repository.root, entry.get("worktree")), False) for entry in there]
    codexs = [(entry, codexs_name(entry.get("worktree")), True) for entry in there]
    return [
        (entry, name, is_codexs)
        for entry, name, is_codexs in clis + codexs
        if name is not None and os.path.realpath(entry["worktree"]) != own
    ]


def list_worktrees(folder, has_detail, proc="/proc", clock=time.monotonic):
    """The worktrees the CLI keeps for the folder's repository, as the list's rows. A lock left by
    this account's `claude`s when their Linux was stopped is taken off on the way. Those that Codex
    keeps for itself come after them, untouched."""
    repository = find_repository(folder)
    entries = listed_worktrees(repository.root)[1:] if repository else []
    earlier = earlier_claudes(repository.common, proc) if repository else {}
    forget_done_claudes(earlier, entries)
    standing = working_directories(proc)
    deadline = clock() + DETAIL_BUDGET_S
    rows, is_partial = [], False
    for entry, name, is_codexs in shown_worktrees(repository, entries) if repository else []:
        path = entry["worktree"]
        if len(rows) >= MAX_WORKTREES:
            is_partial = True
            break
        is_busy, is_late = is_occupied(path, standing), clock() > deadline
        # While something stands in a worktree its lock stays: that is all another account sees of it.
        if not is_busy and not is_late and not is_codexs:
            with contextlib.suppress(OSError, ValueError):
                entry = take_off_earlier_lock(repository, path, entry, earlier, proc) or entry
        row = {
            "path": path,
            "name": name,
            "branch": entry_branch(entry),
            "changes": None,
            "ahead": None,
            "lastActiveAt": None,
            "session": None,
            "isBusy": is_busy,
            "isLocked": "locked" in entry and not is_kept(entry),
        }
        if is_codexs:
            row["keeper"] = "codex"
        if is_late:
            is_partial = True
        else:
            if not is_codexs:
                relink_worktree(repository.root, path)
                if not is_busy and is_settled(path, repository.common):
                    keep_locked(repository, path, name, entry)
            row["session"], row["lastActiveAt"] = last_activity(path, repository.common)
            if has_detail:
                row["changes"], row["ahead"] = work_state(path, row["branch"])
        rows.append(row)
    return {"type": "worktree_list", "isPartial": is_partial, "worktrees": rows}


def worktree_status(folder, path, has_detail):
    """The linked worktree a directory is in and, with `has_detail`, the work it holds. None for
    the folder's own checkout and for what is no linked worktree, one that is gone among them."""
    if not is_plain_path(path):
        raise ValueError("bad path")
    answer = {"type": "worktree_status", "path": path, "worktree": None}
    there = find_repository(path) if os.path.isdir(path) else None
    if there is None or there.git_dir == there.common:
        return answer
    here = find_repository(folder)
    if here is not None and here.top == there.top:
        return answer
    name = managed_name(here.root, there.top) if here is not None and here.root == there.root else None
    if name is not None:
        relink_worktree(here.root, there.top)
    branch = as_branch(ask_git(there.top, ["symbolic-ref", "--quiet", "--short", "HEAD"]))
    changes, ahead = work_state(there.top, branch) if has_detail else (None, None)
    insertions, deletions = changed_lines(there.top) if has_detail else (None, None)
    worktree = {
        "path": there.top,
        "name": name or os.path.basename(there.top),
        "branch": branch,
        "isManaged": name is not None,
        "changes": changes,
        "insertions": insertions,
        "deletions": deletions,
        "ahead": ahead,
    }
    return {**answer, "worktree": worktree}


def outlasts_wait(is_there):
    """Whether something is still there after it got a while to go."""
    time.sleep(SETTLE_S)
    deadline = time.monotonic() + GONE_TIMEOUT_S
    while True:
        is_left = is_there()
        if not is_left or time.monotonic() >= deadline:
            return is_left
        time.sleep(RECHECK_S)


def is_still_used(path, is_plugin_alive, proc, has_wait):
    """Whether something still stands in a worktree. With `has_wait` the tab's own `claude` counts
    too, and both get a while to go."""
    if not has_wait:
        return is_occupied(path, working_directories(proc))
    return outlasts_wait(lambda: is_plugin_alive() or is_occupied(path, working_directories(proc)))


def read_proc(proc, name, most=MAX_STAT_BYTES):
    """The start of one of /proc's files."""
    descriptor = os.open(os.path.join(proc, name), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        return os.read(descriptor, most)
    finally:
        os.close(descriptor)


def process_start(pid, proc="/proc"):
    """When a process started, in clock ticks after boot: field 22 of /proc/<pid>/stat. None when
    that cannot be read."""
    try:
        text = read_proc(proc, os.path.join(str(pid), "stat"))
        # The name in parentheses may hold spaces and parentheses of its own; field 3 follows it.
        start = text[text.rindex(b")") + 1 :].split()[19]
        return int(start) if START_TICKS.fullmatch(start) else None
    except (OSError, ValueError, IndexError):
        return None


def boot_id(proc="/proc"):
    """The kernel's name for this start of Linux, a new one each time; None when it cannot be read."""
    try:
        name = read_proc(proc, "sys/kernel/random/boot_id").decode("ascii", "replace").strip()
    except OSError:
        return None
    return name if BOOT_ID.fullmatch(name) else None


def booted_at(proc="/proc"):
    """When this Linux started, in seconds; None when it cannot be read. The kernel's `btime` moves
    with the clock, which is set forward after the computer slept; /proc keeps the time it was
    mounted at. The earlier of the two is never too late."""
    try:
        told = BOOT_TIME.search(read_proc(proc, "stat", MAX_KERNEL_STAT_BYTES))
        return min(int(told[1]), os.lstat(proc).st_mtime) if told else None
    except OSError:
        return None


def lock_owner(reason):
    """(pid, start) of the `claude` a lock's reason names; None for one that names none."""
    owner = LOCK_OWNER.search(reason) if isinstance(reason, str) else None
    return (int(owner[1]), int(owner[2])) if owner else None


def is_held_by(reason, plugin):
    """Whether a lock's reason names the tab's own `claude`, (pid, start) as the bridge learned
    them. A lock another account's VM or the Mac put on the shared folder never does, and nothing
    does when the start could not be read."""
    owner = lock_owner(reason)
    return owner is not None and owner == plugin


def is_gone(plugin, is_plugin_alive, proc):
    """Whether the tab's own `claude` runs no more: its pid is free, or a later process has it."""
    now = process_start(plugin[0], proc)
    return not is_plugin_alive() if now is None else now != plugin[1]


def listed_entry(repository, path):
    """Git's entry for a working tree. Character for character: a folder git does not list is
    never touched."""
    for entry in listed_worktrees(repository.root)[1:]:
        if entry.get("worktree") == path and "prunable" not in entry and "bare" not in entry:
            return entry
    return None


def managed_worktree(folder, path):
    """(repository, name, git's entry) of one of the CLI's worktrees that the folder does not
    stand in; else why there is none to change: "refused", or "gone" for one git does not list."""
    repository = find_repository(folder)
    if repository is None or not is_plain_path(path):
        return "refused"
    if not path.startswith(os.path.join(repository.root, ".claude", "worktrees") + "/"):
        return "refused"
    entry = listed_entry(repository, path)
    if entry is None:
        return "gone"
    name = managed_name(repository.root, path)
    own = (os.path.realpath(repository.root), os.path.realpath(repository.top))
    if name is None or os.path.realpath(path) in own:
        return "refused"
    return repository, name, entry


def is_kept(entry):
    return entry.get("locked") == KEEP_REASON


def set_kept(repository, path, is_on):
    """Puts the keeping lock on a worktree, or takes it off. True when git did."""
    lock = ["lock", "--reason", KEEP_REASON] if is_on else ["unlock"]
    return run_git(repository.root, ["worktree", *lock, "--", path], is_detached=True)[0] == 0


def keep_locked(repository, path, name, entry):
    """Locks one of the CLI's worktrees on a Windows shared folder that holds no lock, so that git
    on Windows keeps it too. Only one on the CLI's own branch for it: a task's worktree, on a
    `cm/…` branch, is the collaboration's to remove. Any lock already on it stays as it is."""
    is_clis = entry_branch(entry) == "worktree-" + name
    if repository.root.startswith(WINDOWS_SHARES) and is_clis and "locked" not in entry:
        set_kept(repository, path, True)


def is_settled(path, common, clock=time.time):
    """Whether a worktree's HEAD was written long enough ago that the CLI is done setting it up."""
    written = head_time(path, common)
    return written is not None and written < (clock() - KEEP_AFTER_S) * 1000


def take_off_lock(repository, path, reason):
    """Unlocks a worktree if its lock still gives the reason it was judged by: a `claude` that came
    meanwhile puts its own there. Git's entry as it then is, None when it lists none."""
    entry = listed_entry(repository, path)
    is_same = entry is not None and entry.get("locked") == reason
    if is_same and run_git(repository.root, ["worktree", "unlock", "--", path], is_detached=True)[0] == 0:
        del entry["locked"]
    return entry


def take_off_left_lock(repository, path, entry, plugin, is_plugin_alive, proc):
    """Unlocks a worktree whose lock the tab's own `claude` did not take off on its way out, which
    it never does when it is hung up. Git's entry as it then is, None when it lists none."""
    reason = entry.get("locked")
    if not is_held_by(reason, plugin) or not is_gone(plugin, is_plugin_alive, proc):
        return entry
    return take_off_lock(repository, path, reason)


def repository_key(common):
    """The repository's part of a note's name."""
    return hashlib.sha256(common.encode()).hexdigest()[:24]


def claude_notes():
    """The notes in BASE, by their names alone."""
    found = []
    with contextlib.suppress(OSError), os.scandir(BASE) as entries:
        for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
            told = CLAUDE_NOTE.fullmatch(entry.name)
            if told:
                found.append(ClaudeNote(entry.path, told[1], (int(told[2]), int(told[3])), told[4]))
    return found


def note_claude(claude, proc="/proc"):
    """Notes a `claude`, (pid, start), that runs in this Linux now. There is no note without its
    repository or the name of this start of Linux."""
    with contextlib.suppress(Exception):
        boot = boot_id(proc)
        repository = find_repository(tab_folder()) if boot else None
        if repository is None:
            return
        name = f"claude-{boot}-{claude[0]}-{claude[1]}-{repository_key(repository.common)}"
        os.close(os.open(os.path.join(BASE, name), os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600))
        forget_spare_claudes(boot, proc)


def start_claude_note(claude):
    """Notes the tab's own `claude` on a thread of its own: git has to be asked for the repository,
    and the plugin's request does not wait for that."""
    if None not in claude:
        threading.Thread(target=note_claude, args=(claude,), daemon=True).start()


def forget_spare_claudes(boot, proc):
    """Deletes the notes past MAX_CLAUDE_NOTES, never that of a `claude` that runs. First go those
    that ended in this start of Linux, whose bridges took their locks off; the oldest ahead."""
    notes = claude_notes()
    spare = len(notes) - MAX_CLAUDE_NOTES
    if spare <= 0:
        return
    ended = [note for note in notes if note.boot != boot or process_start(note.claude[0], proc) != note.claude[1]]
    ended.sort(key=lambda note: (note.boot != boot, os.lstat(note.path).st_mtime))
    for note in ended[:spare]:
        os.unlink(note.path)


def earlier_claudes(common, proc):
    """This account's `claude`s of a repository that went with an earlier start of its Linux: the
    path of each one's note, and its (pid, start)."""
    key = repository_key(common)
    noted = [note for note in claude_notes() if note.repository == key]
    boot = boot_id(proc) if noted else None
    return {note.path: note.claude for note in noted if boot is not None and note.boot != boot}


def forget_done_claudes(earlier, entries):
    """Deletes the notes of `claude`s of an earlier start of Linux that no lock names any more."""
    owners = {lock_owner(entry.get("locked")) for entry in entries}
    for path, claude in earlier.items():
        if claude not in owners:
            with contextlib.suppress(OSError):
                os.unlink(path)


def take_off_earlier_lock(repository, path, entry, earlier, proc):
    """Unlocks a worktree whose lock one of the `earlier` `claude`s left. A later one, here or in
    another account's Linux, may have the same pid and start by chance: a lock written since this
    Linux started stays. Git's entry as it then is, None when it lists none."""
    reason = entry.get("locked")
    owner = lock_owner(reason)
    if owner not in earlier.values() or process_start(owner[0], proc) == owner[1]:
        return entry
    written, booted = written_at(path, repository.common, "locked"), booted_at(proc)
    if written is None or booted is None or written >= booted:
        return entry
    return take_off_lock(repository, path, reason)


def removal_answer(reason, is_branch_deleted=False):
    """What a removal comes to: done, or why not."""
    is_done = reason in ("", "gone")
    return {"type": "worktree_removed", "ok": is_done, "reason": reason, "isBranchDeleted": is_branch_deleted}


def remove_worktree(folder, path, is_forced, has_wait, is_plugin_alive, plugin_process, proc="/proc"):
    """Removes one of the CLI's worktrees, and its branch when that is the CLI's own for it."""
    found = managed_worktree(folder, path)
    if isinstance(found, str):
        return removal_answer(found)
    repository, name, entry = found
    is_used = is_still_used(path, is_plugin_alive, proc, has_wait)
    if has_wait:
        # The tab's own `claude` may have removed or unlocked it on its way out, or left its lock.
        entry = listed_entry(repository, path)
        if entry is not None:
            entry = take_off_left_lock(repository, path, entry, plugin_process(), is_plugin_alive, proc)
    if entry is not None and not is_used:
        entry = take_off_earlier_lock(repository, path, entry, earlier_claudes(repository.common, proc), proc)
    if entry is None:
        return removal_answer("gone")
    was_kept = is_kept(entry)
    if "locked" in entry and not was_kept:
        return removal_answer("locked")
    if is_used:
        return removal_answer("busy")
    if was_kept and not set_kept(repository, path, False):
        return removal_answer("locked")
    removed = remove_unlocked(repository, name, entry, path, is_forced)
    if was_kept and not removed["ok"]:
        set_kept(repository, path, True)
    return removed


def remove_unlocked(repository, name, entry, path, is_forced):
    """Removes one of the CLI's worktrees that holds no lock and that nothing stands in."""
    branch = entry_branch(entry)
    # Git keeps a clean worktree's submodules unless forced: it is left to say so.
    has_submodules = os.path.lexists(os.path.join(path, ".gitmodules"))
    aside = None if not is_forced and has_submodules else set_aside(repository, path)
    # Looked at once its files are aside, a worktree takes no work in between unnoticed.
    if not is_forced and work_state(path, branch, aside) != (0, 0):
        if aside is not None:
            put_back(aside, path)
        return removal_answer("dirty")
    force = ["--force"] if is_forced or aside is not None else []
    code = run_git(repository.root, ["worktree", "remove", *force, "--", path], REMOVAL_TIMEOUT_S, True)[0]
    if code != 0:
        if aside is not None:
            put_back(aside, path)
        # Git refuses a worktree that is not clean: without force, work came since it was looked at.
        return removal_answer("failed" if force or code is None else "dirty")
    if aside is not None:
        clear_away([aside, *stale_asides(os.path.dirname(aside))])
    if branch != "worktree-" + name:
        return removal_answer("")
    return removal_answer("", run_git(repository.root, ["branch", "-D", "--", branch], is_detached=True)[0] == 0)


def move_entries(source, target, kept=()):
    """Renames what the folder `source` holds into the folder `target`, but the names in `kept`,
    never over anything already there: (how many moved, how many stayed)."""
    moved = stayed = 0
    with contextlib.ExitStack() as folders:
        here = os.open(source, DIRECTORY)
        folders.callback(os.close, here)
        there = os.open(target, DIRECTORY)
        folders.callback(os.close, there)
        for name in itertools.islice(os.listdir(here), MAX_SET_ASIDE):
            if name in kept:
                continue
            try:
                os.lstat(name, dir_fd=there)
                stayed += 1
                continue
            except FileNotFoundError:
                pass
            except OSError:
                stayed += 1
                continue
            try:
                os.rename(name, name, src_dir_fd=here, dst_dir_fd=there)
                moved += 1
            except OSError:
                stayed += 1
    return moved, stayed


def set_aside(repository, path):
    """Moves what one of the CLI's worktrees holds, but its `.git`, into a new folder beside it.
    The folder, or None when nothing moved; what would not move stays for git to delete."""
    aside = os.path.join(repository.root, ".claude", "worktrees", ASIDE_PREFIX + os.urandom(6).hex())
    try:
        os.mkdir(aside, 0o700)
    except OSError:
        return None
    try:
        moved = move_entries(path, aside, kept=(".git",))[0]
    except OSError:
        moved = 0
    if moved > 0:
        return aside
    with contextlib.suppress(OSError):
        os.rmdir(aside)
    return None


def put_back(aside, path):
    """Returns to a worktree what set_aside moved out of it. What cannot go back keeps its folder,
    renamed so that no removal clears it away."""
    try:
        stayed = move_entries(aside, path)[1]
    except OSError:
        stayed = 1
    with contextlib.suppress(OSError):
        if stayed == 0:
            os.rmdir(aside)
        else:
            folder, name = os.path.split(aside)
            os.rename(aside, os.path.join(folder, KEPT_PREFIX + name[len(ASIDE_PREFIX) :]))


def stale_asides(folder, clock=time.time):
    """Folders set aside by removals whose deleting stopped before it was done."""
    found = []
    with contextlib.suppress(OSError), os.scandir(folder) as entries:
        for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
            is_aside = entry.name.startswith(ASIDE_PREFIX) and entry.is_dir(follow_symlinks=False)
            if is_aside and entry.stat(follow_symlinks=False).st_mtime < clock() - ASIDE_STALE_S:
                found.append(entry.path)
                if len(found) == MAX_STALE_ASIDE:
                    break
    return found


def clear_away(paths):
    """Deletes folders set aside, in a process of its own that outlives the bridge."""
    quiet = subprocess.DEVNULL
    try:
        process = subprocess.Popen(
            ["rm", "-rf", "--", *paths], stdin=quiet, stdout=quiet, stderr=quiet, start_new_session=True
        )
    except OSError:
        return
    threading.Thread(target=process.wait, daemon=True).start()


def release_worktree(folder, path, has_wait, is_plugin_alive, plugin_process, proc="/proc"):
    """Takes off the lock the tab's own `claude` left on one of the CLI's worktrees, once that
    `claude` is gone; any other lock stays. `ok` says no lock of the tab's is left on it."""
    found = managed_worktree(folder, path)
    if isinstance(found, str):
        return {"type": "worktree_released", "ok": found == "gone"}
    repository, name, entry = found
    if has_wait:
        outlasts_wait(is_plugin_alive)
        entry = listed_entry(repository, path)
    plugin = plugin_process()
    if entry is not None:
        entry = take_off_left_lock(repository, path, entry, plugin, is_plugin_alive, proc)
    if entry is not None:
        keep_locked(repository, path, name, entry)
    return {"type": "worktree_released", "ok": entry is None or not is_held_by(entry.get("locked"), plugin)}


def leaves_lock(common, plugin):
    """Whether a lock on any of the repository's worktrees names the tab's own `claude`. Read from
    git's own files: git reads far more of each worktree to list them."""
    with contextlib.suppress(OSError), os.scandir(os.path.join(common, "worktrees")) as entries:
        for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
            with contextlib.suppress(OSError), open(os.path.join(entry.path, "locked"), "rb") as file:
                if is_held_by(file.read(MAX_LOCK_BYTES).decode("utf-8", "replace").strip(), plugin):
                    return True
    return False


def release_left_worktrees(is_plugin_alive, plugin_process, proc="/proc"):
    """As the channel closes: takes off every lock the tab's own `claude` leaves on the CLI's
    worktrees, its subagents' among them, once it is gone. A conversation ended without its tab (from
    a phone, a notification, or for standing idle) has nobody else to ask for it. A removal or a
    release under way ends first."""
    with contextlib.suppress(Exception):
        for change in worktree_changes:
            change.join()
        folder, plugin = tab_folder(), plugin_process()
        repository = find_repository(folder) if None not in plugin else None
        if repository is None or not leaves_lock(repository.common, plugin):
            return
        outlasts_wait(is_plugin_alive)
        for entry in listed_worktrees(repository.root)[1:]:
            if is_held_by(entry.get("locked"), plugin):
                release_worktree(folder, entry.get("worktree"), False, is_plugin_alive, plugin_process, proc)


def add_exclusion(repository):
    """Appends the CLI's worktree folder to the repository's own exclude file."""
    named = ask_git(repository.root, ["rev-parse", "--git-path", "info/exclude"])
    if not named:
        return False
    path = os.path.join(repository.root, named)
    if not os.path.realpath(path).startswith(os.path.realpath(repository.common) + "/"):
        return False
    try:
        os.makedirs(os.path.dirname(path), exist_ok=True)
        # Read as well, for the one byte that tells whether the last line has its end.
        flags = os.O_RDWR | os.O_APPEND | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK
        descriptor = os.open(path, flags, 0o644)
    except OSError:
        return False
    try:
        info = os.fstat(descriptor)
        if not stat.S_ISREG(info.st_mode):
            return False
        is_cut = info.st_size > 0 and os.pread(descriptor, 1, info.st_size - 1) != b"\n"
        os.write(descriptor, (b"\n" if is_cut else b"") + IGNORE_LINE)
        return True
    except OSError:
        return False
    finally:
        os.close(descriptor)


def ignore_worktrees(folder):
    """Has git ignore the CLI's worktree folder, unless it already does."""
    repository = find_repository(folder)
    is_done = repository is not None and (is_ignored(repository.root) or add_exclusion(repository))
    return {"type": "worktree_ignored", "ok": bool(is_done)}


def holds_session(folder, key):
    try:
        return stat.S_ISREG(os.lstat(os.path.join(folder, f"{key}.jsonl")).st_mode)
    except OSError:
        return False


def session_folder(key):
    """Where a session's file is: with the folder's own sessions, else with those of one of its
    repository's worktrees, which the CLI keeps under the worktree's own path."""
    own = project_folder(tab_folder())
    if not SESSION_ID.fullmatch(key) or holds_session(own, key):
        return own
    try:
        repository = find_repository(tab_folder())
        if repository is None:
            return own
        prefix = os.path.basename(project_folder(os.path.join(repository.root, ".claude", "worktrees") + "/"))
        projects = os.path.dirname(own)
        with os.scandir(projects) as entries:
            for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
                folder = os.path.join(projects, entry.name)
                is_worktree = entry.name.startswith(prefix) and entry.is_dir(follow_symlinks=False)
                if is_worktree and holds_session(folder, key):
                    return folder
    except (OSError, ValueError):
        pass
    return own


def lane_of(command):
    """Which lane a command runs in; the app's worktreeRequests.ts `laneOf` says the same."""
    kind = command.get("type")
    if kind in ("worktree_remove", "worktree_release"):
        return "change"
    is_counted = kind in ("list_worktrees", "worktree_status") and command.get("detail") is True
    return "detail" if is_counted else "quick"


def answer_worktree(emit, command, is_plugin_alive, plugin_process, lane):
    request = command["requestId"]
    try:
        if not worktree_slots[lane].acquire(timeout=QUEUE_TIMEOUT_S):
            raise TimeoutError("two are still running")
        try:
            kind, folder = command["type"], tab_folder()
            # A removal or a release keeps its own limits: cut short, git could be left halfway.
            with bounded(None if lane == "change" else COMMAND_BUDGET_S):
                answer = run_worktree_command(kind, folder, command, is_plugin_alive, plugin_process)
        finally:
            worktree_slots[lane].release()
        emit({**answer, "requestId": request})
    except Exception:
        # Says nothing of paths or of what git printed: the app shows its own words.
        emit({"type": "worktree_failed", "requestId": request})
    finally:
        worktree_queue[lane].release()


def run_worktree_command(kind, folder, command, is_plugin_alive, plugin_process):
    if kind == "repo_info":
        return repo_info(folder)
    if kind == "list_worktrees":
        return list_worktrees(folder, command.get("detail") is True)
    if kind == "worktree_status":
        return worktree_status(folder, command.get("path"), command.get("detail") is True)
    if kind == "worktree_remove":
        is_forced, has_wait = command.get("force") is True, command.get("wait") is True
        return remove_worktree(folder, command.get("path"), is_forced, has_wait, is_plugin_alive, plugin_process)
    if kind == "worktree_release":
        has_wait = command.get("wait") is True
        return release_worktree(folder, command.get("path"), has_wait, is_plugin_alive, plugin_process)
    if kind == "worktree_ignore":
        return ignore_worktrees(folder)
    raise ValueError("not a worktree command")


def start_worktree(emit, command, is_plugin_alive, plugin_process):
    """Answers on its own thread, two at a time in each lane, so git never holds up what a person
    is doing. `plugin_process` gives (pid, start) of the tab's own `claude`, None for what is not
    known."""
    request = command.get("requestId")
    if not isinstance(request, str) or not REQUEST_ID.fullmatch(request):
        return
    lane = lane_of(command)
    if not worktree_queue[lane].acquire(blocking=False):
        emit({"type": "worktree_failed", "requestId": request})
        return
    # A removal or a release is seen through even when the channel closes, so git is not left halfway.
    arguments = (emit, command, is_plugin_alive, plugin_process, lane)
    thread = threading.Thread(target=answer_worktree, args=arguments, daemon=lane != "change")
    if lane == "change":
        worktree_changes.append(thread)
    thread.start()
