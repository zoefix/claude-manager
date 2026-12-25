"""The files of the session's folder, for the chat view's `@` list.

Sent after worktrees.py, just before bridge.py, as one program; it uses gitrepo.py's git and
history.py's request ids. Only names are read: git's own list of the folder's files where it is in
a repository, else a walk that never follows a link. A folder is listed only when it is the
bridge's own, lies inside it, or lies inside a worktree the CLI keeps for its repository. The
answer is plain text the app may put in a draft, and nothing else is done with it.
"""

import heapq
import os
import threading
import time

MAX_FILE_LISTS = 2
MAX_FILE_QUERY = 200
MAX_FILE_LIMIT = 50
FILE_LIMIT = 12
MAX_FILES_LISTED = 50000
MAX_FILE_PATH = 1024
FILE_CACHE_S = 5
MAX_FILE_CACHE = 4
FILE_WALK_S = 2
# Each level of the walk holds one folder open.
MAX_WALK_DEPTH = 64
MAX_LS_FILES_OUTPUT = 8 * 1024 * 1024
LS_FILES = ("ls-files", "-z", "--cached", "--others", "--exclude-standard")
WALK_SKIPPED = frozenset((".git", "node_modules", ".venv", "venv", "__pycache__", "target", ".cache"))
FOLDER_FLAGS = os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY

file_list_slots = threading.BoundedSemaphore(MAX_FILE_LISTS)
file_cache_lock = threading.Lock()
# By real folder: (when it was listed, its entries, whether the list was cut).
file_cache = {}


def is_listed_path(path):
    """A path the wire takes: relative, bounded, printable, with no `..` segment."""
    return (
        0 < len(path) <= MAX_FILE_PATH
        and not path.startswith("/")
        and not UNPRINTABLE.search(path)
        and ".." not in path.split("/")
    )


def is_inside(path, folder):
    return path == folder or path.startswith(folder.rstrip("/") + "/")


def in_managed_worktree(own, real):
    """Whether `real` lies inside one of the worktrees the CLI keeps for `own`'s repository. Git
    is asked about `real` only once it lies where those worktrees are."""
    here = find_repository(own)
    if here is None or not is_inside(real, os.path.join(here.root, ".claude", "worktrees") + "/"):
        return False
    there = find_repository(real)
    if there is None or there.root != here.root or there.git_dir == there.common:
        return False
    return managed_name(here.root, there.top) is not None


def file_list_root(root):
    """The real folder a listing is for: the bridge's own when `root` is None. Raises for one that
    may not be listed."""
    own = os.path.realpath(tab_folder())
    if root is None:
        real = own
    else:
        real = os.path.realpath(root)
        if not is_inside(real, own) and not in_managed_worktree(own, real):
            raise ValueError("not the session's folder")
    if not os.path.isdir(real):
        raise ValueError("not a folder")
    return real


def git_files(folder):
    """(the files git lists under `folder`, tracked or untracked but not ignored, whether the list
    was cut); None where git would not say, as outside a repository."""
    try:
        code, printed = run_git(folder, list(LS_FILES), GIT_TIMEOUT_S, False, MAX_LS_FILES_OUTPUT)
    except NoGit:
        return None
    if code != 0:
        return None
    # Every name ends with a NUL, so what follows the last one is empty or was cut short.
    names = printed.split(b"\0")[:-1]
    files, is_cut = [], len(printed) >= MAX_LS_FILES_OUTPUT
    for name in names:
        try:
            files.append(name.decode("utf-8"))
        except UnicodeDecodeError:
            continue
    return files, is_cut


def open_folder(name, dir_fd=None):
    """A folder opened without following a link, and its listing."""
    descriptor = os.open(name, FOLDER_FLAGS, dir_fd=dir_fd)
    try:
        return descriptor, os.scandir(descriptor)
    except OSError:
        os.close(descriptor)
        raise


def walk_files(folder, clock=time.monotonic):
    """(the files under `folder`, whether the walk stopped short). Links are listed by name and
    never entered; each folder is opened without following one, so none leads out of `folder`."""
    deadline = clock() + FILE_WALK_S
    files, is_cut = [], False
    stack = [(*open_folder(folder), "")]
    try:
        while stack:
            descriptor, entries, prefix = stack[-1]
            try:
                entry = next(entries, None)
            except OSError:
                entry = None
            if entry is None:
                entries.close()
                os.close(descriptor)
                stack.pop()
                continue
            if len(files) >= MAX_FILES_LISTED or clock() > deadline:
                is_cut = True
                break
            path = prefix + entry.name
            if not is_listed_path(path):
                continue
            if entry.is_dir(follow_symlinks=False):
                if entry.name in WALK_SKIPPED or len(stack) >= MAX_WALK_DEPTH:
                    continue
                try:
                    stack.append((*open_folder(entry.name, descriptor), path + "/"))
                except OSError:
                    continue
            elif entry.is_file(follow_symlinks=False) or entry.is_symlink():
                files.append(path)
    finally:
        for descriptor, entries, _ in stack:
            entries.close()
            os.close(descriptor)
    return files, is_cut


def file_entry(path, is_dir):
    """An entry as the ranking reads it: (path, is_dir, path lower-cased, name lower-cased, segments)."""
    lower = path.lower()
    bare = lower[:-1] if is_dir else lower
    return (path, is_dir, lower, bare.rpartition("/")[2], bare.count("/") + 1)


def with_folders(files):
    """Every file, and every folder above one with a trailing `/`, as entries."""
    entries, folders, seen = [], set(), set()
    for path in files:
        is_folder = path.endswith("/")
        if path in seen or not is_listed_path(path):
            continue
        seen.add(path)
        if not is_folder:
            entries.append(file_entry(path, False))
        end = len(path) - 1 if is_folder else path.rfind("/")
        while end > 0:
            folder = path[: end + 1]
            if folder in folders:
                break
            folders.add(folder)
            entries.append(file_entry(folder, True))
            end = path.rfind("/", 0, end)
    return entries


def listed_files(folder, clock=time.monotonic):
    """(the folder's entries, whether the list was cut), from a list made in the last 5 seconds
    when there is one."""
    now = clock()
    with file_cache_lock:
        cached = file_cache.get(folder)
        if cached is not None and 0 <= now - cached[0] < FILE_CACHE_S:
            return cached[1], cached[2]
    found = git_files(folder)
    files, is_cut = found if found is not None else walk_files(folder, clock)
    if len(files) > MAX_FILES_LISTED:
        files, is_cut = files[:MAX_FILES_LISTED], True
    entries = with_folders(files)
    with file_cache_lock:
        # A long list is large: none is kept past its time.
        for key in [key for key, kept in file_cache.items() if not 0 <= now - kept[0] < FILE_CACHE_S]:
            del file_cache[key]
        if folder not in file_cache and len(file_cache) >= MAX_FILE_CACHE:
            del file_cache[min(file_cache, key=lambda key: file_cache[key][0])]
        file_cache[folder] = (now, entries, is_cut)
    return entries, is_cut


def file_rank(entry, query):
    """How well an entry answers a lower-cased query, 0 best; None when it does not."""
    _, _, path, name, _ = entry
    if path.startswith(query):
        return 0
    if name.startswith(query):
        return 1
    if query in name:
        return 2
    if query in path:
        return 3
    rest = iter(path)
    return 4 if all(character in rest for character in query) else None


def best_files(entries, query, limit):
    """The first `limit` entries for `query`: by rank, then fewer segments, a shorter path, the path."""
    query = query.lower()
    ranked = []
    for entry in entries:
        rank = file_rank(entry, query)
        if rank is not None:
            ranked.append((rank, entry[4], len(entry[0]), entry[0], entry[1]))
    return [{"path": path, "isDir": is_dir} for _, _, _, path, is_dir in heapq.nsmallest(limit, ranked)]


def file_request(command):
    """(query, root, limit) of a `list_files`; raises when one is not as the wire allows."""
    query, root = command.get("query"), command.get("root")
    limit = command.get("limit", FILE_LIMIT)
    if not isinstance(query, str) or len(query) > MAX_FILE_QUERY:
        raise ValueError("bad query")
    if root is not None and not (
        isinstance(root, str)
        and root.startswith("/")
        and len(root) <= MAX_PATH_CHARS
        and not UNPRINTABLE.search(root)
        and ".." not in root.split("/")
    ):
        raise ValueError("bad root")
    if type(limit) is not int or not 1 <= limit <= MAX_FILE_LIMIT:
        raise ValueError("bad limit")
    return query, root, limit


def answer_file_list(emit, request, query, root, limit):
    try:
        entries, is_cut = listed_files(file_list_root(root))
        emit({"type": "files", "requestId": request, "entries": best_files(entries, query, limit), "isPartial": is_cut})
    except Exception:
        # Says nothing of paths or of what git printed: the app shows its own words.
        emit({"type": "files_failed", "requestId": request})
    finally:
        file_list_slots.release()


def start_file_list(emit, command):
    """Answers a `list_files` on its own thread, two at a time; one past those fails at once."""
    request = command.get("requestId")
    if not isinstance(request, str) or not REQUEST_ID.fullmatch(request):
        return
    try:
        query, root, limit = file_request(command)
    except ValueError:
        emit({"type": "files_failed", "requestId": request})
        return
    if not file_list_slots.acquire(blocking=False):
        emit({"type": "files_failed", "requestId": request})
        return
    try:
        threading.Thread(target=answer_file_list, args=(emit, request, query, root, limit), daemon=True).start()
    except RuntimeError:
        file_list_slots.release()
        emit({"type": "files_failed", "requestId": request})
