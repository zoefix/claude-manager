# Which of the account's MCP servers go into Codex's settings for the whole machine: prints what
# follows the defaults there.
# Usage, as the user: settings.py <root> <home> <lately>, with a JSON object on standard input
# that has, by name, what stands in the file for each server, and with a file of our own open for
# writing as descriptor 8. root: empty but in tests. lately: a file that has, on a line each, the
# folders where conversations were about to open.
#
# Codex puts all settings together, field by field. It opens no conversation, and its service
# does not start, once a server has two ways to be reached there (`command`, `url`), or none: as
# one has that the person turned off and the account no longer gives. So a name they gave a way
# to is theirs, and one they only say more of is ours, or gets something that does nothing. Their
# files are only read, and one that Codex cannot read either says nothing: of that it tells them
# itself.

import fcntl
import functools
import glob
import json
import os
import re
import select
import stat
import sys
import time
import tomllib
import zlib

# What Codex takes with this one way alone.
GOES_WITH = {
    "command": {"args", "cwd", "env", "env_vars"},
    "url": {
        "auth",
        "bearer_token_env_var",
        "env_http_headers",
        "http_headers",
        "http_headers_helper",
        "oauth",
        "oauth_resource",
    },
}
# Something there is, and an address where nobody listens.
NOTHING = {"command": "true", "url": "http://127.0.0.1:9/"}
MAX_SIZE = 1024 * 1024
# How many seconds their own files may take, and then those in projects.
PATIENCE = 2
WAITING = 8

# TOML's strings and comments, what stands between them, and single characters.
PART = re.compile(
    r'"""(?:[^\\]|\\.)*?"{3,5}'
    r"|'''.*?'{3,5}"
    r'|"(?:[^"\\\n]|\\.)*"'
    r"|'[^'\n]*'"
    r"|#[^\n]*"
    r"""|[^"'#{}\[\],\n]+"""
    r"|.",
    re.DOTALL,
)
ESCAPE = re.compile(r"\\(?:e|x([0-9A-Fa-f]{2})|.)", re.DOTALL)
# Not the one that says how far a time zone is off.
CLOCK = re.compile(r"(?<![\d:+-])(\d\d:\d\d)(?![\d:])")


def spelled_out(escape):
    if escape[0] == r"\e":
        return r"\u001b"
    return rf"\u00{escape[1]}" if escape[1] else escape[0]


def plainer(text):
    """The same in TOML 1.0. Codex also reads what 1.1 added, and `tomllib` does not."""
    parts, opened = [], []
    for part in PART.findall(text.replace("\r\n", "\n")):
        if part[0] == '"':
            part = ESCAPE.sub(spelled_out, part)
        elif part in ("{", "["):
            opened.append(part)
        elif part in ("}", "]"):
            opened = opened[:-1]
            while part == "}" and parts and parts[-1].strip() in ("", ","):
                if parts.pop() == ",":
                    break
        elif part[0] in "\n#":
            part = " " if opened[-1:] == ["{"] else part
        elif part[0] != "'":
            part = CLOCK.sub(r"\1:00", part)
        parts.append(part)
    return "".join(parts)


def read(path):
    with open(os.open(path, os.O_RDONLY | os.O_NONBLOCK), "rb") as file:
        if not stat.S_ISREG(os.fstat(file.fileno()).st_mode):
            return ""
        text = file.read(MAX_SIZE + 1)
    return text.decode("utf-8-sig") if len(text) <= MAX_SIZE else ""


def settings_at(path):
    try:
        text = read(path)
        try:
            return tomllib.loads(text)
        except ValueError:
            return tomllib.loads(plainer(text))
    except (OSError, ValueError, RecursionError):
        return {}


def tables(settings, key):
    """The tables below `key`, by name."""
    found = settings.get(key)
    entries = found.items() if isinstance(found, dict) else ()
    return {name: entry for name, entry in entries if isinstance(entry, dict)}


def said(path):
    """Of the settings at `path`: which projects they trust, and what each server has."""
    settings = settings_at(path)
    projects = tables(settings, "projects").items()
    return {
        "trusts": [path for path, project in projects if project.get("trust_level") == "trusted"],
        "servers": {name: list(server) for name, server in tables(settings, "mcp_servers").items()},
    }


def of_their_own():
    """What their own settings say, and then those of their profiles."""
    folder = f"{root}{home}/.codex"
    profiles = sorted(glob.glob(f"{glob.escape(folder)}/*.config.toml"))
    return [said(path) for path in (f"{folder}/config.toml", *profiles)]


def opened_lately():
    try:
        with open(lately, encoding="utf-8", errors="surrogateescape", newline="\n") as file:
            return file.read().split("\n")
    except OSError:
        return []


def is_repository(folder):
    """As Codex tells: what a worktree has there is a file, and a folder may be none."""
    place = f"{root}{folder}/.git"
    return os.path.exists(f"{place}/HEAD") if os.path.isdir(place) else os.path.exists(place)


def where_it_counts(folder):
    """The folders whose settings Codex goes by in `folder`: that one and those above it as far
    as the repository, or that one alone where there is none."""
    above = [folder]
    while not is_repository(above[-1]):
        parent = os.path.dirname(above[-1])
        if parent == above[-1]:
            return [folder]
        above.append(parent)
    return above


def of_projects(folders):
    """The servers in the settings that count in each."""
    places = sorted({place for folder in folders for place in where_it_counts(folder)})
    return [said(f"{root}{place}/.codex/config.toml")["servers"] for place in places]


def by_mount(folders):
    """`folders` by where they are mounted: a share answers for all of them, or for none."""
    try:
        with open("/proc/self/mountinfo", "rb") as table:
            points = [line.split()[4] for line in table]
    except OSError:
        points = []
    # Spaces and backslashes are written in octal there.
    octal = functools.partial(re.sub, rb"\\([0-7]{3})", lambda code: bytes([int(code[1], 8)]))
    points = [os.fsdecode(octal(point)).rstrip("/") for point in points]
    groups = {}
    for folder in folders:
        within = [point for point in points if f"{root}{folder}/".startswith(f"{point}/")]
        groups.setdefault(max(within, key=len, default=""), []).append(folder)
    return groups


def answer(name, job, pipe):
    """The process of its own that `job` runs in. Nobody who waits for this program to be done
    is to wait for that one."""
    nowhere = os.open(os.devnull, os.O_RDWR)
    for stream in range(3):
        os.dup2(nowhere, stream)
    try:
        # Whoever still waits there from an earlier time has this.
        place = zlib.crc32(os.fsencode(name))
        fcntl.lockf(WAITING, fcntl.LOCK_EX | fcntl.LOCK_NB, 1, place)
        found = json.dumps(job()).encode()
        fcntl.lockf(WAITING, fcntl.LOCK_UN, 1, place)
        with open(pipe, "wb") as out:
            out.write(found)
    finally:
        os._exit(0)


def answers(jobs):
    """What each job comes to, by name. One that reads from a share that does not answer waits
    there for good, and nothing ends it: so each has a process of its own, a single one waits in
    any place, and what takes too long is left out."""
    pipes, found = {}, {}
    for name, job in jobs.items():
        ours, theirs = os.pipe()
        if os.fork() == 0:
            for other in (ours, *pipes):
                os.close(other)
            answer(name, job, theirs)
        os.close(theirs)
        pipes[ours] = name, []
    until = time.monotonic() + PATIENCE
    while pipes:
        ready, _, _ = select.select(list(pipes), [], [], max(0, until - time.monotonic()))
        if not ready:
            break
        for pipe in ready:
            name, parts = pipes[pipe]
            if part := os.read(pipe, 65536):
                parts.append(part)
                continue
            del pipes[pipe]
            if parts:
                found[name] = json.loads(b"".join(parts))
    return found


def quoted(text):
    # TOML's escapes are JSON's, but it also wants DEL escaped.
    return json.dumps(text, ensure_ascii=False).replace("\x7f", "\\u007f")


def way(server):
    return next((way for way in GOES_WITH if way in server), None)


def way_of_the_rest(server):
    return next((way for way, more in GOES_WITH.items() if more.intersection(server)), None)


def stand_in(name, way, is_off):
    lines = [
        "",
        "# The account has no such server, but your settings say something of one.",
        f"[mcp_servers.{quoted(name)}]",
        f"{way} = {quoted(NOTHING[way])}",
        *(["enabled = false"] if is_off else []),
        "",
    ]
    return "\n".join(lines)


def left(ours, own, others):
    """What stands in the file for each server, once they have their names. own: what their own
    settings say of servers. others: the same of every other file that can count with it."""
    by_name = {}
    for servers in (own, *others):
        for name, server in servers.items():
            by_name.setdefault(name, []).append(server)
    result = dict(ours)
    for name, servers in by_name.items():
        given = next(filter(None, map(way, servers)), None)
        needed = given or next(filter(None, map(way_of_the_rest, servers)), None)
        ours_is = way(tomllib.loads(ours[name])["mcp_servers"][name]) if name in ours else None
        if ours_is and not given and needed in (None, ours_is):
            continue
        result.pop(name, None)
        # One of their files says more of it than there is wherever another does not count.
        is_whole = way(own.get(name, ())) or all(map(way, servers))
        if not is_whole:
            result[name] = stand_in(name, needed or "command", is_off=not given)
    return result


if __name__ == "__main__":
    root, home, lately = sys.argv[1:]
    ours = json.loads(sys.stdin.buffer.read() or b"{}")
    found = answers({"own": of_their_own})
    if not found:
        sys.exit("the person's settings do not answer")
    own, *profiles = found["own"]
    # Codex may come to trust a folder only as it opens the conversation, and goes by it then.
    folders = [*opened_lately(), *(path for each in found["own"] for path in each["trusts"])]
    groups = by_mount(sorted({os.path.normpath(path) for path in folders if path[:1] == "/"}))
    found = answers({at: functools.partial(of_projects, group) for at, group in groups.items()})
    others = [settings["servers"] for settings in profiles]
    others += [servers for at in sorted(found) for servers in found[at]]
    sys.stdout.buffer.write("".join(left(ours, own["servers"], others).values()).encode())
