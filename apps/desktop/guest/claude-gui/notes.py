"""Shared notes folders, one per group of sessions: a conversation and every sub-session under it.

Sent after files.py, just before bridge.py; uses history.py's `config_home` and request ids. Below
the home folder each step goes by folder descriptor and never through a link. A group's folder is
kept while a session of the group has its file, and for two days after it last changed.
"""

import fcntl
import itertools
import os
import re
import stat
import threading
import time

NOTES_HOME = os.path.expanduser("~")
NOTES_PATH = (".local", "share", "claude-manager", "session-notes")
NOTES_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,127}")
NOTES_FLAGS = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
MAX_NOTES_MEMBERS = 1000
MAX_MEMBERS_BYTES = MAX_NOTES_MEMBERS * 130
MAX_NOTES_SCAN = 100000
MAX_NOTES_DEPTH = 32
NOTES_SWEEP_S = 24 * 3600
NOTES_GRACE_S = 2 * 24 * 3600
CODEX_ID = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")


def is_notes_id(value):
    return isinstance(value, str) and NOTES_ID.fullmatch(value) is not None


def open_notes(parent, name, is_made=True, is_ours=True):
    """`name` in the folder `parent`: this user's folder and no link, made 0700 when missing."""
    if is_made:
        try:
            os.mkdir(name, 0o700, dir_fd=parent)
        except FileExistsError:
            pass
    folder = os.open(name, NOTES_FLAGS, dir_fd=parent)
    try:
        info = os.fstat(folder)
        if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid():
            raise OSError("not this user's folder")
        if is_made and is_ours and stat.S_IMODE(info.st_mode) != 0o700:
            os.fchmod(folder, 0o700)
    except BaseException:
        os.close(folder)
        raise
    return folder


def notes_root(is_made=True):
    if not os.path.isabs(NOTES_HOME):
        raise OSError("no home folder")
    folder = os.open(NOTES_HOME, os.O_RDONLY | os.O_DIRECTORY)
    try:
        for depth, name in enumerate(NOTES_PATH):
            # .local and share may be the person's own, with their own modes.
            inner = open_notes(folder, name, is_made, depth >= 2)
            os.close(folder)
            folder = inner
    except BaseException:
        os.close(folder)
        raise
    return folder


def read_members(file):
    """What a members file holds; None for one that is no plain file or too long to trust."""
    if not stat.S_ISREG(os.fstat(file).st_mode):
        return None
    data = os.pread(file, MAX_MEMBERS_BYTES + 1, 0)
    return data if len(data) <= MAX_MEMBERS_BYTES else None


def member_ids(data):
    return {line for line in data.decode("ascii", "replace").split("\n") if NOTES_ID.fullmatch(line)}


def make_notes_folder(group, member=None):
    """Makes the group's folder and answers its path; `member` is also listed as a session of it."""
    if not is_notes_id(group) or (member is not None and not is_notes_id(member)):
        raise ValueError("bad id")
    path = os.path.join(NOTES_HOME, *NOTES_PATH, group)
    # A path the app could not be sent fails here, before anything is made.
    path.encode()
    root = notes_root()
    try:
        os.close(open_notes(root, group))
        if member is not None:
            add_member(root, group, member)
    finally:
        os.close(root)
    return path


def add_member(root, group, member):
    members = open_notes(root, ".members")
    try:
        flags = os.O_RDWR | os.O_CREAT | os.O_APPEND | os.O_NOFOLLOW | os.O_NONBLOCK
        file = os.open(group, flags, 0o600, dir_fd=members)
    finally:
        os.close(members)
    try:
        # Tabs of the same group may add at once.
        fcntl.flock(file, fcntl.LOCK_EX)
        data = read_members(file)
        known = set() if data is None else member_ids(data)
        if data is None or (len(known) >= MAX_NOTES_MEMBERS and member not in known):
            raise OSError("members list full or unreadable")
        if member not in known:
            # A line cut short by a crash is ended first, so it never runs into this one.
            os.write(file, (b"\n" if data[-1:] not in (b"", b"\n") else b"") + f"{member}\n".encode())
    finally:
        os.close(file)


def claim_sweep(root, now):
    """Whether a sweep is due, marked as done when it is: one bridge sweeps, once a day."""
    flags = os.O_WRONLY | os.O_NOFOLLOW | os.O_NONBLOCK
    try:
        stamp, is_new = os.open(".swept", flags | os.O_CREAT | os.O_EXCL, 0o600, dir_fd=root), True
    except FileExistsError:
        stamp, is_new = os.open(".swept", flags, dir_fd=root), False
    try:
        fcntl.flock(stamp, fcntl.LOCK_EX | fcntl.LOCK_NB)
        info = os.fstat(stamp)
        if not stat.S_ISREG(info.st_mode) or (not is_new and 0 <= now - info.st_mtime < NOTES_SWEEP_S):
            return False
        os.utime(stamp, (now, now))
        return True
    finally:
        os.close(stamp)


def codex_ids(left):
    """The ids in the names of the records Codex keeps, `rollout-<time>-<id>.jsonl`, archived ones
    too; None when there are more than `left`. The app's own service has no CODEX_HOME, a terminal
    may."""
    homes = {os.path.join(NOTES_HOME, ".codex"), os.environ.get("CODEX_HOME")}
    kept_in = ("sessions", "archived_sessions")
    found, folders = set(), [os.path.join(home, name) for home in homes if home for name in kept_in]
    while folders:
        try:
            with os.scandir(folders.pop()) as entries:
                for entry in entries:
                    left -= 1
                    if left < 0:
                        return None
                    if entry.is_dir():
                        folders.append(entry.path)
                    else:
                        found.update(CODEX_ID.findall(entry.name))
        except (FileNotFoundError, NotADirectoryError):
            pass
    return found


def session_ids():
    """Every session id that has a file; None when they could not all be listed."""
    found, left = set(), MAX_NOTES_SCAN
    try:
        with os.scandir(os.path.join(config_home(), "projects")) as projects:
            for project in projects:
                left -= 1
                if left < 0:
                    return None
                if not project.is_dir():
                    continue
                with os.scandir(project.path) as files:
                    for entry in files:
                        left -= 1
                        if left < 0:
                            return None
                        if entry.name.endswith(".jsonl"):
                            found.add(entry.name[:-6])
        codex = codex_ids(left)
    except OSError:
        return None
    return None if codex is None else found | codex


def is_group_kept(root, members, group, live, now):
    """Whether a group's folder stays: a session of it has a file, it changed lately, or that
    cannot be told. Only this user's own folders are ever removed."""
    info = os.stat(group, dir_fd=root, follow_symlinks=False)
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or group in live:
        return True
    times = [info]
    try:
        file = os.open(group, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=members)
    except FileNotFoundError:
        file = None
    if file is not None:
        try:
            data = read_members(file)
            if data is None or member_ids(data) & live:
                return True
            times.append(os.fstat(file))
        finally:
            os.close(file)
    folder = os.open(group, NOTES_FLAGS, dir_fd=root)
    try:
        with os.scandir(folder) as listing:
            entries = list(itertools.islice(listing, MAX_NOTES_SCAN + 1))
        if len(entries) > MAX_NOTES_SCAN:
            return True
        times += [entry.stat(follow_symlinks=False) for entry in entries]
    finally:
        os.close(folder)
    return now - max(max(each.st_mtime, each.st_ctime) for each in times) < NOTES_GRACE_S


def remove_tree(parent, name, budget, depth=0):
    """Removes a folder and all in it without following a link: a link goes, not what it names."""
    budget[0] -= 1
    if depth > MAX_NOTES_DEPTH or budget[0] < 0:
        raise OSError("too much to remove")
    folder = os.open(name, NOTES_FLAGS, dir_fd=parent)
    try:
        with os.scandir(folder) as listing:
            listed = itertools.islice(listing, budget[0] + 1)
            entries = [(entry.name, entry.is_dir(follow_symlinks=False)) for entry in listed]
        for child, is_folder in entries:
            if is_folder:
                remove_tree(folder, child, budget, depth + 1)
            else:
                budget[0] -= 1
                os.unlink(child, dir_fd=folder)
    finally:
        os.close(folder)
    os.rmdir(name, dir_fd=parent)


def remove_unused(root, live, now):
    members = open_notes(root, ".members")
    try:
        with os.scandir(root) as listing:
            groups = [entry.name for entry in itertools.islice(listing, MAX_NOTES_SCAN) if is_notes_id(entry.name)]
        budget = [MAX_NOTES_SCAN]
        for group in groups:
            try:
                if not is_group_kept(root, members, group, live, now):
                    remove_tree(root, group, budget)
                    os.unlink(group, dir_fd=members)
            except OSError:
                pass
    finally:
        os.close(members)


def sweep_notes(now=None):
    """Removes the folders of groups none of whose sessions is left; answers whether it looked.
    Never raises: it runs beside the bridge."""
    now = time.time() if now is None else now
    try:
        root = notes_root(is_made=False)
    except Exception:
        return False
    try:
        if not claim_sweep(root, now):
            return False
        live = session_ids()
        # Without every session listed, no folder is known to be unused.
        if live is not None:
            remove_unused(root, live, now)
        return True
    except Exception:
        return False
    finally:
        os.close(root)


def start_notes_sweep():
    try:
        threading.Thread(target=sweep_notes, daemon=True).start()
    except RuntimeError:
        pass


def answer_notes(emit, command):
    """The app's `notes_folder` and `notes_member`. Never raises: the bridge ends with its loop."""
    try:
        if command.get("type") == "notes_member":
            member = command.get("session")
            if is_notes_id(member):
                make_notes_folder(command.get("group"), member)
            return
        request = command.get("requestId")
        if not isinstance(request, str) or not REQUEST_ID.fullmatch(request):
            return
        try:
            answer = {"type": "notes_folder", "requestId": request, "path": make_notes_folder(command.get("group"))}
        except Exception:
            answer = {"type": "notes_failed", "requestId": request}
        emit(answer)
    except Exception:
        pass
