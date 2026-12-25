"""Reads and replaces ~/.claude/CLAUDE.md or ~/.codex/AGENTS.md as the account's own Linux user.

Never follows a symbolic link, never replaces anything but a regular file, and swaps in a
complete new file with rename(2). Every answer starts with one JSON line; a read follows it
with the file's bytes.
"""

import errno
import fcntl
import hashlib
import json
import os
import pwd
import re
import secrets
import stat
import sys

MAX_BYTES = 256 * 1024
# Whose instructions: their folder in the home folder, and the file in it.
FILES = {"claude": (".claude", "CLAUDE.md"), "codex": (".codex", "AGENTS.md")}
HEADER_LIMIT = 256
REVISION = re.compile(r"[0-9a-f]{64}")


class Refused(Exception):
    def __init__(self, reason):
        super().__init__(reason)
        self.reason = reason


def report(output, state, home, **fields):
    line = json.dumps(dict(state=state, home=home, **fields), separators=(",", ":"))
    output.write(line.encode("utf-8") + b"\n")


def open_folder(home, name, create):
    """The folder `name` in the home folder, or None when there is none and `create` is false."""
    parent = os.open(home, os.O_RDONLY | os.O_DIRECTORY)
    try:
        if create:
            try:
                os.mkdir(name, 0o700, dir_fd=parent)
            except FileExistsError:
                pass
        try:
            folder = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
        except FileNotFoundError:
            return None
        except OSError as error:
            if error.errno in (errno.ELOOP, errno.ENOTDIR):
                raise Refused("folder") from None
            raise
    finally:
        os.close(parent)
    if os.fstat(folder).st_uid != os.getuid():
        os.close(folder)
        raise Refused("owner")
    return folder


def read_current(folder, name):
    """The file's bytes and permission bits, or None when there is no file."""
    try:
        descriptor = os.open(
            name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_NOCTTY, dir_fd=folder
        )
    except FileNotFoundError:
        return None
    except OSError as error:
        if error.errno == errno.ELOOP:
            raise Refused("link") from None
        if error.errno in (errno.ENXIO, errno.EOPNOTSUPP):
            raise Refused("special") from None
        raise
    try:
        metadata = os.fstat(descriptor)
        if not stat.S_ISREG(metadata.st_mode):
            raise Refused("special")
        data = bytearray()
        while len(data) <= MAX_BYTES:
            chunk = os.read(descriptor, MAX_BYTES + 1 - len(data))
            if not chunk:
                break
            data += chunk
        if len(data) > MAX_BYTES:
            raise Refused("size")
        return bytes(data), stat.S_IMODE(metadata.st_mode) & 0o777
    finally:
        os.close(descriptor)


def read(output, home, file):
    folder_name, name = file
    folder = open_folder(home, folder_name, create=False)
    if folder is None:
        return report(output, "missing", home)
    try:
        current = read_current(folder, name)
    finally:
        os.close(folder)
    if current is None:
        return report(output, "missing", home)
    report(output, "present", home)
    output.write(current[0])


def replace(folder, name, data, mode):
    temporary = "." + name + "." + secrets.token_hex(8) + ".tmp"
    descriptor = os.open(
        temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=folder
    )
    try:
        try:
            view = memoryview(data)
            while view:
                view = view[os.write(descriptor, view):]
            os.fchmod(descriptor, mode)
            os.fsync(descriptor)
        finally:
            os.close(descriptor)
        os.rename(temporary, name, src_dir_fd=folder, dst_dir_fd=folder)
    except BaseException:
        try:
            os.unlink(temporary, dir_fd=folder)
        except FileNotFoundError:
            pass
        raise
    os.fsync(folder)


def write(source, output, home, file):
    header = source.readline(HEADER_LIMIT)
    if not header.endswith(b"\n"):
        raise ValueError("invalid header")
    request = json.loads(header)
    if not isinstance(request, dict) or set(request) != {"expected"}:
        raise ValueError("invalid request")
    expected = request["expected"]
    if expected is not None and (type(expected) is not str or not REVISION.fullmatch(expected)):
        raise ValueError("invalid revision")
    data = source.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise Refused("size")
    if b"\0" in data:
        raise ValueError("not text")
    data.decode("utf-8")

    folder_name, name = file
    folder = open_folder(home, folder_name, create=True)
    try:
        # Two saves from Claude Manager never interleave; the lock ends with the descriptor.
        fcntl.flock(folder, fcntl.LOCK_EX)
        current = read_current(folder, name)
        found = None if current is None else hashlib.sha256(current[0]).hexdigest()
        if found != expected:
            return report(output, "changed", home)
        if current is None or current[0] != data:
            replace(folder, name, data, 0o644 if current is None else current[1])
    finally:
        os.close(folder)
    report(output, "saved", home)


def main(arguments, source, output):
    if len(arguments) != 2 or arguments[0] not in FILES or arguments[1] not in ("read", "write"):
        raise ValueError("invalid operation")
    file = FILES[arguments[0]]
    home = pwd.getpwuid(os.getuid()).pw_dir
    try:
        if arguments[1] == "read":
            read(output, home, file)
        else:
            write(source, output, home, file)
    except Refused as refusal:
        report(output, "refused", home, reason=refusal.reason)


if __name__ == "__main__":
    try:
        main(sys.argv[1:], sys.stdin.buffer, sys.stdout.buffer)
        sys.stdout.buffer.flush()
    except BaseException as error:
        print("instructions failed: " + type(error).__name__, file=sys.stderr)
        sys.exit(1)
