#!/usr/bin/env python3
"""Rebuild a stopped account disk in a private, network-isolated maintenance VM."""

import ctypes
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import uuid


SOURCE = Path("/mnt/cm/archive-input/disk.img")
DESTINATION = Path("/mnt/cm/archive-output/disk.img")
ENV = {"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LC_ALL": "C"}
LINUX = "0fc63daf-8483-4772-8e79-3d69d8477de4"
ROOT_TYPES = frozenset({LINUX, "b921b045-1df0-41c3-af44-4c6f280d3fae",
                        "4f68bce3-e8cd-4db1-96e7-fbcaf984b709"})
EFI = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
BIOS = "21686148-6449-6e6f-744e-656564454649"
SWAP = "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f"
SESSION_PATHS = frozenset({
    "projects", "history.jsonl", "debug", "session-env", "todos", "tasks",
    "plans", "file-history", "shell-snapshots", "paste-cache", "transcripts",
})
EXT4_FEATURES = frozenset({
    "has_journal", "ext_attr", "resize_inode", "dir_index", "filetype", "extent",
    "64bit", "flex_bg", "sparse_super", "large_file", "huge_file", "dir_nlink",
    "extra_isize", "metadata_csum", "metadata_csum_seed", "orphan_file",
})
# Set while ext4 is mounted and cleared when it is unmounted: Linux was forced off.
REPLAY_FEATURES = frozenset({"needs_recovery", "orphan_present"})
# Holds the writes of a journal replay, on this worker's own disk.
REPLAY_STORE = Path("/var/tmp")
# Room kept free on the store beyond twice the journal a replay may write.
REPLAY_MARGIN = 64 * 1024 * 1024
DMSETUP = "/usr/sbin/dmsetup"
MAX_ENTRIES = 1_000_000
UUID_FILE = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.jsonl\Z")
# The host logs only these names (cm-instance's archive_export/refusal.rs keeps the same lists).
TOOLS = frozenset({"losetup", "sfdisk", "blockdev", "blkid", "dumpe2fs", "mkfs.ext4",
                   "tune2fs", "e2fsck", "mkfs.vfat", "fsck.vfat", "mkswap", "mount", "umount", "sync", "tar",
                   "dmsetup"})
CODES = frozenset({
    "archive_copy_failed", "cleanup_failed", "codex_sign_in_in_keyring", "config_directory_limit",
    "copied_device_changed",
    "copied_file_attributes_changed", "copied_file_content_changed", "copied_file_metadata_changed",
    "copied_file_type_changed", "copied_hardlinks_changed", "copied_link_changed", "cyclic_guest_link",
    "duplicate_partition", "duplicate_partition_identifier", "escaping_guest_link",
    "external_or_missing_session_alias", "file_name_limit", "filesystem_attributes_unavailable",
    "filesystem_copy_failed", "filesystem_entry_limit", "filesystem_identity_changed",
    "filesystem_read_failed", "filesystem_tool_failed", "filesystem_tool_timeout",
    "filesystem_tools_unavailable", "incorrect_loop_access", "invalid_ext4_geometry", "invalid_fat_identifier",
    "invalid_file_list", "invalid_filesystem_attributes", "invalid_gpt", "invalid_gpt_bounds",
    "invalid_guest_link", "invalid_home", "invalid_identifier", "invalid_loop_device", "invalid_partition",
    "invalid_partition_attributes", "invalid_partition_bounds", "invalid_partition_name",
    "invalid_partition_node", "invalid_partitions", "invalid_prepared_output", "invalid_request",
    "invalid_source_image", "overlapping_partitions", "partition_layout_changed", "partition_node_unavailable",
    "private_mount_namespace_unavailable", "report_write_failed",
    "root_required", "source_check_failed", "source_filesystem_damaged", "source_filesystem_errors",
    "source_filesystem_not_clean", "source_image_changed", "source_recovery_failed",
    "source_recovery_incomplete", "source_recovery_no_room", "source_recovery_unavailable",
    "tool_output_limit", "unclassified_recovery_data", "unclassified_transcript", "unexpected_filesystem_tool",
    "unsafe_session_alias", "unsupported_efi_filesystem", "unsupported_ext4_features",
    "unsupported_ext4_journal", "unsupported_ext4_mount_options", "unsupported_filesystem_label",
    "unsupported_gpt", "unsupported_partition_layout", "unsupported_partition_metadata",
    "unsupported_partition_type", "unsupported_root_filesystem", "unsupported_swap",
})
# What a failed tool's error output says, as one of these words (cm-instance's
# archive_export/vocabulary.rs keeps the same list): the output itself never leaves the worker.
# The first word whose signs appear wins; the texts are those of LC_ALL=C.
CAUSES = (
    ("in_use", (b"Device or resource busy", b"apparently in use by the system", b"is mounted;")),
    ("io_error", (b"Input/output error",)),
    ("connection_lost", (b"Transport endpoint is not connected", b"Software caused connection abort")),
    ("no_space", (b"No space left on device",)),
    ("out_of_memory", (b"Cannot allocate memory", b"Memory allocation failed")),
    ("read_only", (b"Read-only file system",)),
    ("not_supported", (b"Operation not supported",)),
    ("not_permitted", (b"Operation not permitted", b"Permission denied")),
    ("invalid_argument", (b"Invalid argument",)),
    ("missing_device", (b"No such device", b"No such file or directory")),
    ("short_write", (b"short write",)),
    ("short_read", (b"short read",)),
    ("too_many_inodes", (b"too many inodes", b"inodes_count", b"requested number of inodes")),
    ("too_small", (b"Not enough space to build proposed filesystem",
                   b"larger than apparent device size", b"Device size reported to be zero")),
)
CAUSE_WORDS = frozenset(word for word, _ in CAUSES)
# Progress lines share the host's 64 KiB stderr budget, so there are never many.
PROGRESS_LINES = 400
PROGRESS = {"lines": 0, "last": 0.0, "percent": None, "phase": None}
# Claude Code's second place (docs/engines.md), in the home folder, and what its preparation
# moved aside there: whole folders of conversations.
SECOND_PLACE = ".claude-desktop"
KEPT_ASIDE = re.compile(r".+\.kept-[0-9a-f]{8}")
# Codex keeps everything in `~/.codex`. Of that only what the person writes there goes along, and no
# link; all else stays behind, whatever a later Codex adds: its sign-in is for one computer, and a
# copy has no conversations.
CODEX_HOME = ".codex"
CODEX_GOES = frozenset({
    "config.toml", "AGENTS.md", "AGENTS.override.md", "hooks.json", "environments.toml", "rules",
    "skills", "prompts", "agents", "themes",
})
# Settings the person keeps under a name, as `codex --profile` takes one.
CODEX_PROFILE = re.compile(r"[A-Za-z0-9_-]+\.config\.toml")
# Of what stays behind: its sign-ins, the number it gave this computer and its conversations. They
# stay as well where a link or a second name leads to them, and in another folder that Codex was
# told to use.
CODEX_PRIVATE = frozenset({
    ".credentials.json", "gateway_oauth.json", "secrets", "installation_id", "sessions",
    "archived_sessions", "session_index.jsonl", "history.jsonl", "attachments", "generated_images",
    "memories", "shell_snapshots", "log",
})
CODEX_DATABASE = re.compile(r"[a-z_]+_[0-9]+\.sqlite(?:-wal|-shm|-journal)?")
CODEX_HISTORY = re.compile(r"thread_history_[0-9]+\.sqlite")
CODEX_SIGN_IN = re.compile(r".*auth.*\.json.*", re.IGNORECASE)
CODEX_SIGN_IN_LIMIT = 1024 * 1024
# What Claude Manager puts into Linux for Codex. Every start writes it anew, with the addresses,
# ports and keys of the computer it is on. Those with True can also be somebody else's.
CODEX_OURS = (
    ("usr/local/lib/cm/codex", False), ("etc/cm/codex-servers.json", False),
    ("etc/systemd/system/cm-codex.service", False), ("usr/local/bin/codex", True),
    ("etc/codex/config.toml", True), ("etc/codex/requirements.toml", True),
)
# Its programs, what enables its service, and what a power cut left of a file being written.
CODEX_OURS_TOO = re.compile("|".join([
    r"usr/local/libexec/cm/\.?codex-[^/]+", r"etc/systemd/system/[^/]+/cm-codex\.service",
    *(re.sub(r"([^/]+)\Z", r"\\.\1", re.escape(path)) + r"\.cm-[^/]{6}" for path, _ in CODEX_OURS)]))
CODEX_NOTE = b"Written by Claude Manager"
# Linux's own log, and what each line of the service, and of what Codex runs in it, has there: the
# addresses it could not reach, and commands as they were given to sudo.
SYSTEM_LOG = re.compile(r"var/log/journal/.+\.journal~?")
CODEX_LINE = b"_SYSTEMD_UNIT=cm-codex.service"
# Pictures on their way into a conversation, which a relay that was killed leaves there.
CODEX_IMAGES = ".cache/cm/codex-images"
# The name of its sign-in in a keyring, where it goes when the person's settings say so.
CODEX_KEYRING = b"Codex Auth"
KEYRING_LIMIT = 16 * 1024 * 1024
# The address Claude Code records, with the bound account.rs's reader keeps.
CLAUDE_EMAIL_LIMIT = 254
CLAUDE_JSON_LIMIT = 32 * 1024 * 1024


class Refused(Exception):
    """A refusal with a code from CODES and, when a tool failed, that tool, its exit status and
    what its error output said, as a word from CAUSES."""

    def __init__(self, code, tool=None, status=None, cause=None):
        super().__init__(code)
        self.tool = tool
        self.status = status
        self.cause = cause


def require(condition, code):
    if not condition:
        raise Refused(code)


def progress(phase, done, total, final=False):
    """Tells the host how far a pass got: once a second at most, and only when it moved."""
    state = PROGRESS
    if total <= 0 or state["lines"] >= PROGRESS_LINES:
        return
    done = max(0, min(int(done), int(total)))
    percent = done * 100 // total
    now = time.monotonic()
    if not final and state["phase"] == phase and (percent == state["percent"]
                                                  or now - state["last"] < 1.0):
        return
    state.update(lines=state["lines"] + 1, last=now, percent=percent, phase=phase)
    try:
        sys.stderr.write("cm-progress %s %d %d\n" % (phase, done, total))
        sys.stderr.flush()
    except (OSError, ValueError):
        pass


def used_bytes(path):
    try:
        info = os.statvfs(path)
    except OSError:
        return None
    return (info.f_blocks - info.f_bfree) * info.f_frsize


def cause(errors):
    """What a tool's error output in `errors` says, as a word from CAUSES, or None."""
    errors.seek(0)
    text = errors.read(1024 * 1024)
    return next((word for word, signs in CAUSES if any(sign in text for sign in signs)), None)


def command(arguments, *, data=None, pass_fds=(), timeout=1800, refusal="filesystem_tool_failed",
            exits=None, output=True):
    """Runs a filesystem tool; a non-zero exit refuses with `exits[status]`, else `refusal`."""
    tool = Path(arguments[0]).name
    require(tool in TOOLS, "unexpected_filesystem_tool")
    with tempfile.TemporaryFile() as errors:
        try:
            result = subprocess.run(arguments, input=data,
                                    stdout=subprocess.PIPE if output else subprocess.DEVNULL,
                                    stderr=errors, env=ENV, pass_fds=pass_fds,
                                    timeout=timeout, check=False)
        except subprocess.TimeoutExpired:
            raise Refused("filesystem_tool_timeout", tool) from None
        except OSError:
            raise Refused("filesystem_tools_unavailable", tool) from None
        if result.returncode != 0:
            raise Refused((exits or {}).get(result.returncode, refusal), tool, result.returncode,
                          cause(errors))
    if output and len(result.stdout) > 8 * 1024 * 1024:
        raise Refused("tool_output_limit", tool)
    return result.stdout


def canonical_uuid(value):
    require(isinstance(value, str), "invalid_identifier")
    try:
        result = str(uuid.UUID(value))
    except ValueError:
        raise Refused("invalid_identifier") from None
    require(result == value.lower(), "invalid_identifier")
    return result


def parameters(raw):
    require(len(raw) <= 8192, "invalid_request")
    try:
        value = json.loads(raw)
    except (ValueError, UnicodeError):
        raise Refused("invalid_request") from None
    require(isinstance(value, dict) and set(value) in ({"home"}, {"home", "identify"}), "invalid_request")
    require(value.get("identify", True) is True, "invalid_request")
    home = value["home"]
    require(isinstance(home, str) and len(home) <= 4096 and home.startswith("/"),
            "invalid_home")
    require(not any(ord(c) < 32 or ord(c) == 127 for c in home), "invalid_home")
    require(not any(part in {"", ".", ".."} for part in home.split("/")[1:]),
            "invalid_home")
    require(len(PurePosixPath(home).parts) >= 3, "invalid_home")
    return home, "identify" in value


def partition_table(value, device, length):
    require(isinstance(value, dict) and set(value) == {"partitiontable"}, "invalid_gpt")
    table = value["partitiontable"]
    require(isinstance(table, dict) and table.get("label") == "gpt"
            and table.get("device") == device and table.get("unit") == "sectors"
            and table.get("sectorsize", 512) == 512, "unsupported_gpt")
    disk_id = canonical_uuid(table.get("id"))
    first, last = table.get("firstlba"), table.get("lastlba")
    require(type(first) is int and type(last) is int
            and 34 <= first <= last < length // 512 - 1, "invalid_gpt_bounds")
    records = table.get("partitions")
    require(isinstance(records, list) and 1 <= len(records) <= 128, "invalid_partitions")
    parts, numbers, identities, occupied = [], set(), set(), []
    for record in records:
        require(isinstance(record, dict), "invalid_partition")
        require(set(record) <= {"node", "start", "size", "type", "uuid", "name", "attrs"},
                "unsupported_partition_metadata")
        node = record.get("node", "")
        match = re.fullmatch(re.escape(device) + r"p([1-9][0-9]{0,2})", node)
        require(match is not None, "invalid_partition_node")
        number = int(match.group(1))
        require(number <= 128 and number not in numbers, "duplicate_partition")
        start, size = record.get("start"), record.get("size")
        require(type(start) is int and type(size) is int and size > 0
                and first <= start <= last and start + size - 1 <= last,
                "invalid_partition_bounds")
        kind = canonical_uuid(record.get("type"))
        require(kind in ROOT_TYPES | {EFI, BIOS, SWAP}, "unsupported_partition_type")
        identity = canonical_uuid(record.get("uuid"))
        require(identity not in identities, "duplicate_partition_identifier")
        name, attrs = record.get("name", ""), record.get("attrs", "")
        require(isinstance(name, str) and len(name) <= 36 and name.isascii()
                and not any(ord(c) < 32 or ord(c) == 127 for c in name), "invalid_partition_name")
        require(isinstance(attrs, str) and len(attrs) <= 256
                and re.fullmatch(r"[A-Za-z0-9:, ]*", attrs) is not None, "invalid_partition_attributes")
        numbers.add(number)
        identities.add(identity)
        occupied.append((start, start + size))
        parts.append({"number": number, "start": start, "size": size, "type": kind,
                      "uuid": identity, "name": name, "attrs": attrs})
    occupied.sort()
    require(all(a[1] <= b[0] for a, b in zip(occupied, occupied[1:])), "overlapping_partitions")
    require(sum(part["type"] in ROOT_TYPES for part in parts) == 1
            and sum(part["type"] == EFI for part in parts) == 1
            and sum(part["type"] == BIOS for part in parts) <= 1
            and sum(part["type"] == SWAP for part in parts) <= 1, "unsupported_partition_layout")
    return {"id": disk_id, "first": first, "last": last, "parts": sorted(parts, key=lambda p: p["number"])}


def sfdisk_input(table, device):
    lines = ["label: gpt", "label-id: " + table["id"], "unit: sectors",
             "first-lba: " + str(table["first"]), "last-lba: " + str(table["last"]),
             "sector-size: 512"]
    for part in table["parts"]:
        fields = ["start=" + str(part["start"]), "size=" + str(part["size"]),
                  "type=" + part["type"], "uuid=" + part["uuid"]]
        if part["name"]:
            fields.append("name=" + json.dumps(part["name"]))
        if part["attrs"]:
            fields.append("attrs=" + json.dumps(part["attrs"]))
        lines.append(device + "p" + str(part["number"]) + " : " + ", ".join(fields))
    return ("\n".join(lines) + "\n").encode("ascii")


def attributes(device):
    raw = command(["/usr/sbin/blkid", "--probe", "--output", "export", device])
    result = {}
    for line in raw.decode("utf-8", "strict").splitlines():
        key, separator, value = line.partition("=")
        require(separator and key not in result, "invalid_filesystem_attributes")
        result[key] = value
    if "LABEL" in result:
        raw_label = command(["/usr/sbin/blkid", "--probe", "--output", "value", "--match-tag", "LABEL", device])
        require(raw_label.endswith(b"\n") and b"\n" not in raw_label[:-1], "unsupported_filesystem_label")
        result["LABEL"] = raw_label[:-1].decode("utf-8", "strict")
    return result


def ext4_fields(raw):
    fields = {}
    for line in raw.decode("utf-8", "strict").splitlines():
        key, separator, value = line.partition(":")
        if separator:
            fields[key.strip()] = value.strip()
    return fields


def needs_replay(fields):
    """Whether ext4 was left mounted, as when Linux is forced off: its journal and orphan list
    still hold changes, which Linux applies when it next mounts it. Any other unusual state is
    for ext4_settings to refuse."""
    features = set(fields.get("Filesystem features", "").split())
    return (fields.get("Filesystem state") == "clean" and "has_journal" in features
            and bool(features & REPLAY_FEATURES) and features <= EXT4_FEATURES | REPLAY_FEATURES)


def require_clean(fields):
    state = fields.get("Filesystem state", "")
    require("with errors" not in state, "source_filesystem_errors")
    require(state == "clean", "source_filesystem_not_clean")


def journal_bytes(fields):
    """The size of an internal journal, which a replay may write in full; anything else, such as a
    journal on another device, is not replayed."""
    require(fields.get("Journal inode") == "8" and "Journal device" not in fields
            and "Journal UUID" not in fields, "unsupported_ext4_journal")
    size = re.fullmatch(r"([0-9]{1,9})([kM])", fields.get("Total journal size", ""))
    require(size is not None, "unsupported_ext4_journal")
    return int(size.group(1)) * (1024 if size.group(2) == "k" else 1024 * 1024)


def room(path):
    info = os.statvfs(path)
    return info.f_bavail * info.f_frsize


def view_failed(overlay):
    """Whether a replay view stopped working because its changes found no more room."""
    try:
        status = command([DMSETUP, "status", overlay["name"]], timeout=60).split()
    except Refused:
        status = []
    return status[3:4] in ([b"Invalid"], [b"Overflow"]) or room(overlay["store"]) < REPLAY_MARGIN


def replayed(device, sectors, mounts, overlays, check):
    """`device` as Linux would find it at its next boot. A file system left mounted is read through
    a private copy-on-write view: the kernel replays its journal and orphan list into a sparse file
    on this worker's own disk while the source stays read-only, and with `check` e2fsck then
    confirms, changing nothing, that the result is consistent. Returns the device to read and
    whether it was replayed."""
    fields = ext4_fields(command(["/usr/sbin/dumpe2fs", "-h", device]))
    if not needs_replay(fields):
        return device, False
    # Mount options stored in the file system could switch the replay off or panic this worker.
    require(not fields.get("Mount options"), "unsupported_ext4_mount_options")
    journal = journal_bytes(fields)
    require(os.access(DMSETUP, os.X_OK), "source_recovery_unavailable")
    require(room(REPLAY_STORE) >= 2 * journal + REPLAY_MARGIN, "source_recovery_no_room")
    overlay = {"store": Path(tempfile.mkdtemp(prefix="cm-archive-replay-", dir=REPLAY_STORE)),
               "loop": None, "name": None}
    overlays.append(overlay)
    # As large as the partition, so the replay can never run out of room in the view.
    fd = os.open(overlay["store"] / "changes", os.O_RDWR | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC,
                 0o600)
    try:
        os.ftruncate(fd, sectors * 512)
        loop = command(["/usr/sbin/losetup", "--find", "--show", "/proc/self/fd/" + str(fd)],
                       pass_fds=(fd,)).decode("ascii", "strict").strip()
    finally:
        os.close(fd)
    require(re.fullmatch(r"/dev/loop[0-9]+", loop) is not None, "invalid_loop_device")
    overlay["loop"] = loop
    name = "cm-archive-" + uuid.uuid4().hex
    # A transient snapshot: the origin is only ever read, the changes live in the loop.
    command([DMSETUP, "create", name, "--table", "0 %d snapshot %s %s N 8" % (sectors, device, loop)],
            timeout=60, refusal="source_recovery_unavailable")
    overlay["name"] = name
    view = "/dev/mapper/" + name
    wait_partition(view)
    # Outside the caller's folders, which it removes with rmdir; `release` takes it away.
    point = overlay["store"] / "view"
    point.mkdir(mode=0o700)
    try:
        command(["/usr/bin/mount", "-t", "ext4", "-o", "ro,nodev,nosuid,noexec,errors=remount-ro", view,
                 str(point)], refusal="source_recovery_failed")
        mounts.append(point)
        command(["/usr/bin/umount", str(point)])
        mounts.remove(point)
    except Refused as error:
        # A replay that ran out of room says nothing about the file system.
        if view_failed(overlay):
            raise Refused("source_recovery_no_room", error.tool, error.status, error.cause) from None
        raise
    finally:
        if point not in mounts:
            point.rmdir()
    require(not view_failed(overlay), "source_recovery_no_room")
    fields = ext4_fields(command(["/usr/sbin/dumpe2fs", "-h", view]))
    require(not set(fields.get("Filesystem features", "").split()) & REPLAY_FEATURES,
            "source_recovery_incomplete")
    require_clean(fields)
    if check:
        # Exit 4 is "errors left uncorrected"; any other failure is e2fsck's own.
        command(["/usr/sbin/e2fsck", "-f", "-n", view], refusal="source_check_failed",
                exits={4: "source_filesystem_damaged"}, output=False)
    return view, True


def release(overlay):
    """Removes a replay view, then the loop and the file that held its changes."""
    if overlay["name"] is not None:
        command([DMSETUP, "remove", "--retry", overlay["name"]], timeout=60)
        overlay["name"] = None
    if overlay["loop"] is not None:
        command(["/usr/sbin/losetup", "--detach", overlay["loop"]], timeout=30)
        overlay["loop"] = None
    require(not os.path.ismount(overlay["store"] / "view"), "cleanup_failed")
    shutil.rmtree(overlay["store"])


def ext4_settings(raw, partition_size):
    fields = ext4_fields(raw)
    require_clean(fields)
    features = fields.get("Filesystem features", "").split()
    require(features and set(features) <= EXT4_FEATURES and "extent" in features
            and "filetype" in features, "unsupported_ext4_features")
    result = {"features": sorted(features)}
    for key, output in [("Block size", "blockSize"), ("Block count", "blocks"),
                        ("Inode size", "inodeSize"), ("Inode count", "inodes"),
                        ("Reserved block count", "reserved")]:
        text = fields.get(key, "")
        require(text.isdigit(), "invalid_ext4_geometry")
        result[output] = int(text)
    require(result["blockSize"] in {1024, 2048, 4096}
            and result["inodeSize"] in {128, 256, 512}
            and result["blocks"] > 0 and result["inodes"] > 0
            and result["blocks"] * result["blockSize"] <= partition_size
            and 0 <= result["reserved"] < result["blocks"], "invalid_ext4_geometry")
    require(fields.get("Default mount options", "") in {"(none)", "user_xattr acl", "acl user_xattr"},
            "unsupported_ext4_mount_options")
    result["mountOptions"] = fields["Default mount options"]
    return result


def below(path, prefixes):
    return any(path == prefix or path.startswith(prefix + "/") for prefix in prefixes)


def unreadable(error):
    # A folder that can't be listed would drop out of both the exclusions and the copy.
    raise Refused("filesystem_read_failed")


def entries(root):
    count = 0
    for folder, dirs, files in os.walk(root, onerror=unreadable, followlinks=False):
        dirs.sort()
        files.sort()
        for name in dirs + files:
            count += 1
            require(count <= MAX_ENTRIES, "filesystem_entry_limit")
            path = Path(folder) / name
            try:
                info = path.lstat()
            except OSError:
                raise Refused("filesystem_read_failed") from None
            yield path.relative_to(root).as_posix(), info


def resolve_guest(root, value):
    pending = [(name, False) for name in PurePosixPath(value).parts[1:]]
    actual, links = [], 0
    while pending:
        name, required = pending.pop(0)
        if name in {"", "."}:
            continue
        if name == "..":
            require(bool(actual), "escaping_guest_link")
            actual.pop()
            continue
        path = root.joinpath(*actual, name)
        try:
            info = path.lstat()
        except FileNotFoundError:
            require(not required, "external_or_missing_session_alias")
            actual.append(name)
            actual.extend(name for name, _ in pending)
            break
        if stat.S_ISLNK(info.st_mode):
            links += 1
            require(links <= 40, "cyclic_guest_link")
            target = os.readlink(path)
            if target.startswith("/"):
                actual = []
            pending = [(name, True) for name in PurePosixPath(target).parts] + pending
            if pending and pending[0][0] == "/":
                pending.pop(0)
        else:
            actual.append(name)
    require(not any(p in {"", ".", ".."} for p in actual), "invalid_guest_link")
    return "/".join(actual)


def native_transcript(path, session_id):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    scanned = 0
    with os.fdopen(fd, "rb") as source:
        for index in range(128):
            line = source.readline(16 * 1024 * 1024 + 1)
            if not line:
                return False
            scanned += len(line)
            require(scanned <= 16 * 1024 * 1024, "unclassified_transcript")
            try:
                record = json.loads(line)
            except (ValueError, UnicodeError):
                continue
            if not isinstance(record, dict):
                continue
            if record.get("sessionId") == session_id and record.get("type") in {
                    "user", "assistant", "system", "summary", "progress", "queue-operation",
                    "custom-title", "agent-name", "last-prompt", "file-history-snapshot"}:
                return True
            if (record.get("type") == "file-history-snapshot"
                    and isinstance(record.get("snapshot"), dict)
                    and isinstance(record.get("messageId"), str)):
                return True
        require(not source.read(1), "unclassified_transcript")
    return False


def require_alias(resolved, home):
    """Refuses a link to a folder with all kinds of things in it: they would all stay behind."""
    require(resolved not in {"", "."}, "unsafe_session_alias")
    require(resolved not in {"bin", "sbin", "usr", "etc", "lib", "lib64", "boot",
                             "dev", "proc", "sys", "run", "var", "home", "Users",
                             home.lstrip("/"), "root"}, "unsafe_session_alias")


def on_this_disk(root, path):
    """Where `path` of the guest really is, as the guest names it without the first slash; None
    when this disk has nothing there."""
    try:
        resolved = resolve_guest(root, "/" + path)
    except Refused as refused:
        if str(refused) == "external_or_missing_session_alias":
            return None
        raise
    return resolved if os.path.lexists(root / resolved) else None


def small_file(path, limit):
    """What a file holds; None for anything else and for one larger than `limit`."""
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_size > limit:
        return None
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)
        with os.fdopen(fd, "rb") as file:
            return file.read(limit)
    except OSError:
        raise Refused("filesystem_read_failed") from None


def holds(path, sign):
    """Whether `sign` is anywhere in the file at `path`, of any size."""
    before = b""
    try:
        with open(path, "rb") as file:
            while part := file.read(4 * 1024 * 1024):
                if sign in before + part:
                    return True
                before = part[-len(sign):]
    except OSError:
        raise Refused("filesystem_read_failed") from None
    return False


def folders_in(root, path):
    """The folders in the guest's folder `path`, links to one not among them."""
    place = on_this_disk(root, path)
    if place is None or not stat.S_ISDIR((root / place).lstat().st_mode):
        return []
    return [place + "/" + entry.name for entry in sorted(os.scandir(root / place), key=lambda e: e.name)
            if entry.is_dir(follow_symlinks=False)]


def user_homes(root, home):
    """Every home folder there is."""
    return dict.fromkeys([home.lstrip("/"), "root", *folders_in(root, "home"), *folders_in(root, "Users")])


def codex_homes(root, home):
    """Where Codex keeps its files for each user of the guest."""
    found = set()
    for user in user_homes(root, home):
        place = on_this_disk(root, user + "/" + CODEX_HOME)
        if place is not None and stat.S_ISDIR((root / place).lstat().st_mode):
            require_alias(place, home)
            found.add(place)
    return found


def codex_worktrees(root, home):
    """How many folders of `codex --worktree` stay behind. What was not committed there yet is
    nowhere else."""
    return sum(any(not stat.S_ISDIR(info.st_mode) for _, info in entries(root / tree))
               for place in codex_homes(root, home)
               if not (root / place / "worktrees").is_symlink()
               for tree in folders_in(root, place + "/worktrees"))


def codex_in_keyring(root, home):
    """Whether Codex keeps its sign-in in a keyring, where nothing can be left out: whatever else
    the person keeps there is encrypted along with it. Names are not, or stand there as MD5."""
    signs = (CODEX_KEYRING, hashlib.md5(CODEX_KEYRING, usedforsecurity=False).hexdigest().encode())
    for user in user_homes(root, home):
        place = on_this_disk(root, user + "/.local/share/keyrings")
        if place is None or not stat.S_ISDIR((root / place).lstat().st_mode):
            continue
        for path in (root / place).iterdir():
            held = small_file(path, KEYRING_LIMIT) or b""
            if any(sign in held for sign in signs):
                return True
    return False


def is_codex_setting(name, info):
    """Whether `name`, as a user's `~/.codex` has it, is what the person wrote there."""
    top, _, rest = name.partition("/")
    return not stat.S_ISLNK(info.st_mode) and (
        top in CODEX_GOES
        or not rest and stat.S_ISREG(info.st_mode) and CODEX_PROFILE.fullmatch(top) is not None)


def is_codex_private(name):
    """Whether `name`, right in a folder of Codex's, is a sign-in or conversations."""
    return (name in CODEX_PRIVATE or name.startswith("auth.json")
            or CODEX_DATABASE.fullmatch(name) is not None)


def is_codex_sign_in(path):
    """Whether the file at `path` is a ChatGPT sign-in as Codex saves it, wherever it was put."""
    try:
        record = json.loads(small_file(path, CODEX_SIGN_IN_LIMIT) or b"")
    except (ValueError, UnicodeError, RecursionError):
        return False
    tokens = record.get("tokens") if isinstance(record, dict) else None
    return (isinstance(tokens, dict) and {"access_token", "refresh_token"} <= set(tokens)
            and bool({"OPENAI_API_KEY", "auth_mode", "last_refresh"} & set(record)))


def names_in(folders, name):
    """`name` as each of `folders` it is in has it."""
    return [name[len(folder) + 1:] for folder in folders if name.startswith(folder + "/")]


class CodexFiles:
    """What of Codex stays behind when the Linux at `root` is copied."""

    def __init__(self, root, home):
        self.root, self.home = root, home
        self.homes = codex_homes(root, home)
        # With the other folders it was told to use; and those where its databases are.
        self.places, self.databases = set(self.homes), set()
        # What is private wherever it is, and what Claude Manager put there.
        self.private, self.ours = set(), set()
        for user in user_homes(root, home):
            self.keep_private(user + "/" + CODEX_IMAGES)
        for path, can_be_theirs in CODEX_OURS:
            folder, _, base = path.rpartition("/")
            place = on_this_disk(root, folder)
            if place is not None and not (can_be_theirs and self.is_theirs(place + "/" + base)):
                self.ours.add(place + "/" + base)

    def is_theirs(self, path):
        """As `is_foreign` in codex/common.sh: an empty one is ours, after a power cut."""
        place = self.root / path
        if not os.path.lexists(place):
            return False
        held = small_file(place, 1024 * 1024)
        return held is None or bool(held) and CODEX_NOTE not in held

    def look(self, name, info):
        """Takes note of `name`; every entry there is comes by here once."""
        folder, _, base = name.rpartition("/")
        if CODEX_OURS_TOO.fullmatch(name):
            self.ours.add(name)
        elif not stat.S_ISREG(info.st_mode):
            return
        elif SYSTEM_LOG.fullmatch(name):
            if holds(self.root / name, CODEX_LINE):
                self.ours.add(name)
        elif base == "installation_id":
            if any(other.startswith("auth.json") or CODEX_DATABASE.fullmatch(other)
                   for other in os.listdir(self.root / folder)):
                self.places.add(folder)
        elif CODEX_HISTORY.fullmatch(base):
            self.databases.add(folder)
        elif CODEX_SIGN_IN.fullmatch(base) and is_codex_sign_in(self.root / name):
            self.private.add(name)

    def settle(self):
        """Once all were seen: where links to what is private lead is private too."""
        for folder in self.places:
            for entry in os.scandir(self.root / folder):
                if entry.is_symlink() and is_codex_private(entry.name):
                    self.keep_private(folder + "/" + entry.name)

    def keep_private(self, path):
        """Whatever `path` of the guest leads to."""
        place = on_this_disk(self.root, path)
        if place is not None:
            require_alias(place, self.home)
            self.private.add(place)

    def is_private(self, name):
        """Whether it stays behind under any other name it has as well."""
        folder, _, base = name.rpartition("/")
        return (any(is_codex_private(inner.split("/", 1)[0]) for inner in names_in(self.places, name))
                or below(name, self.private)
                or folder in self.databases and CODEX_DATABASE.fullmatch(base) is not None)

    def stays(self, name, info):
        return (any(not is_codex_setting(inner, info) for inner in names_in(self.homes, name))
                or below(name, self.ours) or self.is_private(name))


def exclusions(root, home):
    configs = {home.lstrip("/") + "/.claude", "root/.claude"}
    prefixes = set()
    codex = CodexFiles(root, home)
    for name, info in entries(root):
        codex.look(name, info)
        parts = PurePosixPath(name).parts
        if parts[-2:-1] == (SECOND_PLACE,) and KEPT_ASIDE.fullmatch(parts[-1]):
            prefixes.add(name)
        if parts[-1] in (".claude", SECOND_PLACE) and (stat.S_ISDIR(info.st_mode) or stat.S_ISLNK(info.st_mode)):
            configs.add(name)
        if parts[-1] == "history.jsonl" and stat.S_ISREG(info.st_mode):
            fd = os.open(root / name, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
            with os.fdopen(fd, "rb") as history:
                line = history.readline(16 * 1024 * 1024 + 1)
            if len(line) <= 16 * 1024 * 1024:
                try:
                    record = json.loads(line)
                except (ValueError, UnicodeError):
                    record = None
                if (isinstance(record, dict)
                        and isinstance(record.get("sessionId"), str)
                        and UUID_FILE.fullmatch(record["sessionId"] + ".jsonl")
                        and isinstance(record.get("display"), str)
                        and isinstance(record.get("project"), str)
                        and record["project"].startswith("/")
                        and type(record.get("timestamp")) in {int, float}):
                    configs.add("/".join(parts[:-1]))
        if stat.S_ISREG(info.st_mode) and UUID_FILE.fullmatch(parts[-1]):
            for index in range(len(parts) - 2):
                if parts[index] == "projects" and index + 2 == len(parts) - 1:
                    config = "/".join(parts[:index])
                    if config in configs or native_transcript(root / name, parts[-1][:-6]):
                        configs.add(config)
        require(len(configs) <= 4096 and len(prefixes) <= 4096, "config_directory_limit")
    for config in configs:
        for name in SESSION_PATHS:
            location = config + "/" + name if config else name
            prefixes.add(location)
            try:
                resolved = resolve_guest(root, "/" + location)
            except Refused as refused:
                # What the second place shares is links into the first, whose own are left out;
                # one whose target is gone names nothing.
                if (PurePosixPath(config).name == SECOND_PLACE
                        and str(refused) == "external_or_missing_session_alias"):
                    continue
                raise
            require_alias(resolved, home)
            prefixes.add(resolved)
    codex.settle()
    identities = set()
    excluded_count = 0
    for name, info in entries(root):
        if below(name, prefixes) or codex.is_private(name):
            excluded_count += 1
            if not stat.S_ISDIR(info.st_mode):
                identities.add((info.st_dev, info.st_ino))
        elif codex.stays(name, info):
            excluded_count += 1
    return prefixes, identities, excluded_count, codex


def file_list(root, destination, home):
    require(not codex_in_keyring(root, home), "codex_sign_in_in_keyring")
    prefixes, identities, excluded, codex = exclusions(root, home)
    recovery = root / "lost+found"
    if recovery.exists():
        require(recovery.is_dir() and not recovery.is_symlink()
                and not any(recovery.iterdir()), "unclassified_recovery_data")
    copied, size, allocated, seen = 0, 0, 0, set()
    with destination.open("xb") as output:
        output.write(b".\0")
        for name, info in entries(root):
            if (below(name, prefixes) or codex.stays(name, info)
                    or (info.st_dev, info.st_ino) in identities):
                continue
            # A socket holds no data and its server makes it again; one left behind by a
            # forced stop (or a tool's control socket in the home folder) is not copied.
            if stat.S_ISSOCK(info.st_mode):
                continue
            output.write(b"./" + os.fsencode(name) + b"\0")
            copied += 1
            if stat.S_ISREG(info.st_mode):
                size += info.st_size
                if (info.st_dev, info.st_ino) not in seen:
                    seen.add((info.st_dev, info.st_ino))
                    allocated += info.st_blocks * 512
        output.flush()
        os.fsync(output.fileno())
    return copied, excluded, size, allocated


def copy_tree(source, target, listing, total=0):
    arguments = ["/usr/bin/tar", "--create", "--file=-", "--format=pax", "--numeric-owner", "--acls",
                 "--xattrs", "--xattrs-include=*", "--sparse", "--one-file-system",
                 "--no-recursion", "--null", "--verbatim-files-from", "--directory", str(source),
                 "--files-from", str(listing)]
    producer = subprocess.Popen(arguments, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=ENV)
    try:
        consumer = subprocess.Popen(["/usr/bin/tar", "--extract", "--file=-", "--numeric-owner",
                                     "--same-owner", "--same-permissions", "--acls", "--xattrs",
                                     "--xattrs-include=*", "--sparse", "--delay-directory-restore",
                                     "--directory", str(target)], stdin=producer.stdout,
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=ENV)
        producer.stdout.close()
        try:
            base = used_bytes(target) if total else None
            deadline = time.monotonic() + 7200
            while True:
                try:
                    status = consumer.wait(timeout=min(1.0, max(0.0, deadline - time.monotonic())))
                    break
                except subprocess.TimeoutExpired:
                    if time.monotonic() >= deadline:
                        raise Refused("filesystem_tool_timeout", "tar") from None
                    used = used_bytes(target) if base is not None else None
                    if used is not None:
                        progress("copy", used - base, total)
            if status != 0 or producer.wait(timeout=30) != 0:
                raise Refused("filesystem_copy_failed", "tar")
            progress("copy", total, total, final=True)
        finally:
            if consumer.poll() is None:
                consumer.kill()
                consumer.wait()
    finally:
        if producer.poll() is None:
            producer.kill()
            producer.wait()


def listed_paths(listing):
    pending = b""
    with listing.open("rb") as stream:
        while block := stream.read(65536):
            pending += block
            while b"\0" in pending:
                name, pending = pending.split(b"\0", 1)
                require(name == b"." or name.startswith(b"./"), "invalid_file_list")
                require(len(name) <= 65536, "file_name_limit")
                yield os.fsdecode(name)
            require(len(pending) <= 65536, "file_name_limit")
    require(not pending, "invalid_file_list")


def digest(path):
    result = hashlib.sha256()
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    with os.fdopen(fd, "rb") as stream:
        while block := stream.read(1024 * 1024):
            result.update(block)
    return result.digest()


def verify_tree(source, target, listing, filesystem, total=0):
    hardlinks, reverse = {}, {}
    checked = 0
    for name in listed_paths(listing):
        original, copied = source / name, target / name
        before, after = original.lstat(), copied.lstat()
        require(stat.S_IFMT(before.st_mode) == stat.S_IFMT(after.st_mode), "copied_file_type_changed")
        if stat.S_ISREG(before.st_mode):
            require(before.st_size == after.st_size and digest(original) == digest(copied),
                    "copied_file_content_changed")
            checked += before.st_size
            progress("check", checked, total)
            if filesystem == "ext4":
                key, value = (before.st_dev, before.st_ino), (after.st_dev, after.st_ino)
                require(hardlinks.setdefault(key, value) == value
                        and reverse.setdefault(value, key) == key, "copied_hardlinks_changed")
        elif stat.S_ISLNK(before.st_mode):
            require(os.readlink(original) == os.readlink(copied), "copied_link_changed")
        elif stat.S_ISCHR(before.st_mode) or stat.S_ISBLK(before.st_mode):
            require(before.st_rdev == after.st_rdev, "copied_device_changed")
        if filesystem == "ext4":
            require((before.st_uid, before.st_gid, stat.S_IMODE(before.st_mode), before.st_mtime_ns)
                    == (after.st_uid, after.st_gid, stat.S_IMODE(after.st_mode), after.st_mtime_ns),
                    "copied_file_metadata_changed")
            before_attrs = {key: os.getxattr(original, key, follow_symlinks=False)
                            for key in os.listxattr(original, follow_symlinks=False)}
            after_attrs = {key: os.getxattr(copied, key, follow_symlinks=False)
                           for key in os.listxattr(copied, follow_symlinks=False)}
            require(before_attrs == after_attrs, "copied_file_attributes_changed")
    progress("check", total, total, final=True)


def wait_partition(path):
    for _ in range(100):
        if os.path.exists(path) and stat.S_ISBLK(os.stat(path).st_mode):
            return
        time.sleep(0.05)
    raise Refused("partition_node_unavailable")


def rebuild(source_part, target, part, work, home, mounts):
    target_part = target + "p" + str(part["number"])
    wait_partition(source_part)
    wait_partition(target_part)
    kind = part["type"]
    if kind == BIOS:
        return 0, 0
    source_attrs = attributes(source_part)
    label = source_attrs.get("LABEL", "")
    require(len(label) <= 16 and label.isascii()
            and all(32 <= ord(c) < 127 for c in label), "unsupported_filesystem_label")
    if kind in ROOT_TYPES | {SWAP}:
        identity = canonical_uuid(source_attrs.get("UUID"))
    else:
        identity = source_attrs.get("UUID", "")
        require(re.fullmatch(r"[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}", identity) is not None,
                "invalid_fat_identifier")
    if kind == SWAP:
        require(source_attrs.get("TYPE") == "swap", "unsupported_swap")
        command(["/usr/sbin/mkswap", "--uuid", identity, "--label", label, target_part])
        return 0, 0
    if kind in ROOT_TYPES:
        require(source_attrs.get("TYPE") == "ext4", "unsupported_root_filesystem")
        settings = ext4_settings(command(["/usr/sbin/dumpe2fs", "-h", source_part]), part["size"] * 512)
        command(["/usr/sbin/mkfs.ext4", "-F", "-q", "-U", identity, "-L", label,
                 "-b", str(settings["blockSize"]), "-I", str(settings["inodeSize"]),
                 "-N", str(settings["inodes"]), "-m", "0", "-O", "none," + ",".join(settings["features"]),
                 "-E", "nodiscard,lazy_itable_init=0,lazy_journal_init=0", target_part, str(settings["blocks"])])
        command(["/usr/sbin/tune2fs", "-r", str(settings["reserved"]), target_part])
        if settings["mountOptions"] != "(none)":
            command(["/usr/sbin/tune2fs", "-o", ",".join(settings["mountOptions"].split()), target_part])
        filesystem, source_options = "ext4", "ro,noload,nodev,nosuid,noexec,errors=remount-ro"
    else:
        require(source_attrs.get("TYPE") == "vfat" and len(label) <= 11
                and source_attrs.get("VERSION") in {"FAT16", "FAT32"}, "unsupported_efi_filesystem")
        command(["/usr/sbin/mkfs.vfat", "-F", source_attrs["VERSION"][3:],
                 "-i", identity.replace("-", ""), "-n", label, target_part])
        filesystem, source_options = "vfat", "ro,nodev,nosuid,noexec"
    before, after = work / ("source-" + str(part["number"])), work / ("target-" + str(part["number"]))
    before.mkdir(mode=0o700)
    after.mkdir(mode=0o700)
    command(["/usr/bin/mount", "-t", filesystem, "-o", source_options, source_part, str(before)])
    mounts.append(before)
    command(["/usr/bin/mount", "-t", filesystem, "-o", "rw,nodev,nosuid,noexec", target_part, str(after)])
    mounts.append(after)
    listing = work / ("entries-" + str(part["number"]))
    copied, excluded, size, allocated = file_list(before, listing, home)
    # Only the Linux file system reports progress: the boot partition takes a moment.
    reported = filesystem == "ext4"
    copy_tree(before, after, listing, allocated if reported else 0)
    verify_tree(before, after, listing, filesystem, size if reported else 0)
    command(["/usr/bin/sync", "--file-system", str(after)])
    command(["/usr/bin/umount", str(after)])
    mounts.remove(after)
    command(["/usr/bin/umount", str(before)])
    mounts.remove(before)
    if kind in ROOT_TYPES:
        command(["/usr/sbin/e2fsck", "-f", "-n", target_part])
    else:
        command(["/usr/sbin/fsck.vfat", "-n", target_part])
    resulting = attributes(target_part)
    require(resulting.get("UUID", "").lower() == identity.lower()
            and resulting.get("LABEL", "") == label, "filesystem_identity_changed")
    return copied, excluded


def claude_account(root, home, folders=()):
    """What Claude Code records in `<home>/.claude.json` (or in `folders` under it) under `oauthAccount`, as the account's own
    reader (account.rs) reads it: the address only. No link is followed and nothing is written;
    anything unusual reads as nobody signed in."""
    fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
    try:
        for part in (*PurePosixPath(home).parts[1:], *folders):
            child = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=fd)
            os.close(fd)
            fd = child
        source = os.open(".claude.json", os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC, dir_fd=fd)
    except OSError:
        return {}
    finally:
        os.close(fd)
    with os.fdopen(source, "rb") as file:
        info = os.fstat(file.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_size > CLAUDE_JSON_LIMIT:
            return {}
        try:
            account = json.loads(file.read(CLAUDE_JSON_LIMIT + 1).decode("utf-8")).get("oauthAccount") or {}
            email = account.get("emailAddress")
        except Exception:
            return {}
    if isinstance(email, str) and len(email) <= CLAUDE_EMAIL_LIMIT:
        return {"emailAddress": email}
    return {}


def identify(home):
    """Who Claude Code in the source's Linux is signed in as, and what of Codex's the person has
    to know of first, read from its file systems mounted read-only before anything is copied, so
    the host can refuse the copy first. A file system left mounted is read with its journal
    replayed the same way the copy replays it, though without the copy's e2fsck check."""
    require(os.geteuid() == 0, "root_required")
    needed = ["losetup", "sfdisk", "blockdev", "blkid", "dumpe2fs", "mount", "umount"]
    require(all(shutil.which(tool, path=ENV["PATH"]) is not None for tool in needed), "filesystem_tools_unavailable")
    libc = ctypes.CDLL(None, use_errno=True)
    require(libc.unshare(0x00020000) == 0, "private_mount_namespace_unavailable")
    command(["/usr/bin/mount", "--make-rprivate", "/"])
    source_fd = os.open(SOURCE, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    loops, mounts, overlays, work = [], [], [], None
    complete = False
    try:
        source_stat = os.fstat(source_fd)
        require(stat.S_ISREG(source_stat.st_mode) and source_stat.st_nlink == 1
                and 4 * 1024 * 1024 <= source_stat.st_size <= 512 * 1024**3
                and source_stat.st_size % 512 == 0, "invalid_source_image")
        loop = command(["/usr/sbin/losetup", "--find", "--show", "--partscan", "--read-only",
                        "/proc/self/fd/" + str(source_fd)], pass_fds=(source_fd,)).decode("ascii", "strict").strip()
        require(re.fullmatch(r"/dev/loop[0-9]+", loop) is not None, "invalid_loop_device")
        loops.append(loop)
        require(command(["/usr/sbin/blockdev", "--getro", loop]).strip() == b"1", "incorrect_loop_access")
        command(["/usr/sbin/sfdisk", "--verify", loop])
        table = partition_table(json.loads(command(["/usr/sbin/sfdisk", "--json", loop])), loop, source_stat.st_size)
        work = Path(tempfile.mkdtemp(prefix="cm-archive-identify-", dir="/run"))
        found, second, worktrees = {}, {}, 0
        for part in table["parts"]:
            if part["type"] not in ROOT_TYPES:
                continue
            device = loop + "p" + str(part["number"])
            wait_partition(device)
            if attributes(device).get("TYPE") != "ext4":
                continue
            device, _ = replayed(device, part["size"], mounts, overlays, check=False)
            command(["/usr/bin/mount", "-t", "ext4", "-o", "ro,noload,nodev,nosuid,noexec,errors=remount-ro", device,
                     str(work)])
            mounts.append(work)
            found = claude_account(work, home)
            second = claude_account(work, home, (SECOND_PLACE,))
            require(not codex_in_keyring(work, home), "codex_sign_in_in_keyring")
            worktrees += codex_worktrees(work, home)
            command(["/usr/bin/umount", str(work)])
            mounts.remove(work)
            if found or second:
                break
        complete = True
        return {"schema": 1, "complete": True, "account": found, "second": second,
                "codexWorktrees": worktrees}
    finally:
        cleanup_ok = unwind(mounts, overlays, loops)
        os.close(source_fd)
        if work is not None and cleanup_ok:
            os.rmdir(work)
        if complete:
            require(cleanup_ok, "cleanup_failed")


def unwind(mounts, overlays, loops):
    """Undoes what a run set up, last first; whether all of it went."""
    cleanup_ok = True
    for undo, items in [(lambda mount: command(["/usr/bin/umount", str(mount)], timeout=30), mounts),
                        (release, overlays),
                        (lambda loop: command(["/usr/sbin/losetup", "--detach", loop], timeout=30), loops)]:
        for item in reversed(items):
            try:
                undo(item)
            except (Refused, OSError, subprocess.SubprocessError):
                cleanup_ok = False
        items.clear()
    return cleanup_ok


def run(home):
    require(os.geteuid() == 0, "root_required")
    require(hasattr(os, "listxattr") and hasattr(os, "getxattr"), "filesystem_attributes_unavailable")
    needed = ["losetup", "sfdisk", "blockdev", "blkid", "dumpe2fs", "mkfs.ext4",
              "tune2fs", "e2fsck", "mkfs.vfat", "fsck.vfat", "mkswap", "mount", "umount", "sync", "tar"]
    require(all(shutil.which(tool, path=ENV["PATH"]) is not None for tool in needed), "filesystem_tools_unavailable")
    libc = ctypes.CDLL(None, use_errno=True)
    require(libc.unshare(0x00020000) == 0, "private_mount_namespace_unavailable")
    command(["/usr/bin/mount", "--make-rprivate", "/"])
    source_fd = os.open(SOURCE, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    target_fd, loops, mounts, overlays, work = None, [], [], [], None
    complete = False
    try:
        source_stat = os.fstat(source_fd)
        require(stat.S_ISREG(source_stat.st_mode) and source_stat.st_nlink == 1
                and 4 * 1024 * 1024 <= source_stat.st_size <= 512 * 1024**3
                and source_stat.st_size % 512 == 0, "invalid_source_image")
        target_fd = os.open(DESTINATION, os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC)
        target_stat = os.fstat(target_fd)
        require(stat.S_ISREG(target_stat.st_mode) and target_stat.st_nlink == 1
                and target_stat.st_size == source_stat.st_size, "invalid_prepared_output")
        os.ftruncate(target_fd, source_stat.st_size)
        os.fsync(target_fd)
        for fd, readonly in [(source_fd, True), (target_fd, False)]:
            args = ["/usr/sbin/losetup", "--find", "--show", "--partscan"]
            if readonly:
                args.append("--read-only")
            args.append("/proc/self/fd/" + str(fd))
            loop = command(args, pass_fds=(fd,)).decode("ascii", "strict").strip()
            require(re.fullmatch(r"/dev/loop[0-9]+", loop) is not None and loop not in loops, "invalid_loop_device")
            loops.append(loop)
            require(command(["/usr/sbin/blockdev", "--getro", loop]).strip() == (b"1" if readonly else b"0"),
                    "incorrect_loop_access")
        source, target = loops
        command(["/usr/sbin/sfdisk", "--verify", source])
        table = partition_table(json.loads(command(["/usr/sbin/sfdisk", "--json", source])), source, source_stat.st_size)
        command(["/usr/sbin/sfdisk", "--no-reread", "--no-tell-kernel", target], data=sfdisk_input(table, target))
        command(["/usr/sbin/blockdev", "--rereadpt", target])
        require(partition_table(json.loads(command(["/usr/sbin/sfdisk", "--json", target])), target,
                                source_stat.st_size) == table, "partition_layout_changed")
        command(["/usr/sbin/sfdisk", "--verify", target])
        work = Path(tempfile.mkdtemp(prefix="cm-archive-copy-", dir="/run"))
        copied, excluded, journal_replayed = 0, 0, False
        for part in table["parts"]:
            device = source + "p" + str(part["number"])
            if part["type"] in ROOT_TYPES:
                wait_partition(device)
                if attributes(device).get("TYPE") == "ext4":
                    device, replay = replayed(device, part["size"], mounts, overlays, check=True)
                    journal_replayed = journal_replayed or replay
            current, removed = rebuild(device, target, part, work, home, mounts)
            copied += current
            excluded += removed
        command(["/usr/sbin/blockdev", "--flushbufs", target])
        for overlay in reversed(overlays):
            release(overlay)
        overlays.clear()
        for loop in reversed(loops):
            command(["/usr/sbin/losetup", "--detach", loop])
        loops.clear()
        os.fsync(target_fd)
        current = os.fstat(source_fd)
        require((current.st_dev, current.st_ino, current.st_size, current.st_mtime_ns)
                == (source_stat.st_dev, source_stat.st_ino, source_stat.st_size, source_stat.st_mtime_ns),
                "source_image_changed")
        complete = True
        return {"schema": 1, "complete": True, "sourceReadOnly": True, "historyExcluded": True,
                "filesCopied": copied, "historiesExcluded": excluded,
                "biosBootDataExcluded": any(p["type"] == BIOS for p in table["parts"]),
                "freshFilesystems": True, "partitionIdentityPreserved": True,
                "journalReplayed": journal_replayed}
    finally:
        cleanup_ok = unwind(mounts, overlays, loops)
        if target_fd is not None:
            os.close(target_fd)
        os.close(source_fd)
        if work is not None and cleanup_ok:
            shutil.rmtree(work)
        if complete:
            require(cleanup_ok, "cleanup_failed")


def main():
    identifying = False
    try:
        home, identifying = parameters(sys.stdin.buffer.read(8193))
        result = identify(home) if identifying else run(home)
    except Refused as error:
        result = {"schema": 1, "complete": False, "error": str(error)}
        # Only the tool whose failure is the refusal, never one run while cleaning up, with its
        # exit status and what it said, as a word.
        if error.tool in TOOLS:
            result["tool"] = error.tool
            if type(error.status) is int and -64 <= error.status <= 255:
                result["status"] = error.status
            if error.cause in CAUSE_WORDS:
                result["cause"] = error.cause
    except Exception:
        result = {"schema": 1, "complete": False, "error": "archive_copy_failed"}
    # Identifying writes nothing, not even the receipt the copy leaves.
    if identifying:
        sys.stdout.write(json.dumps(result, separators=(",", ":")) + "\n")
        return 0 if result["complete"] else 1
    try:
        fd = os.open(DESTINATION.parent / "report.json",
                     os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
        with os.fdopen(fd, "wb") as receipt:
            receipt.write(json.dumps(result, separators=(",", ":")).encode("ascii") + b"\n")
            receipt.flush()
            os.fsync(receipt.fileno())
    except OSError:
        result = {"schema": 1, "complete": False, "error": "report_write_failed"}
    sys.stdout.write(json.dumps(result, separators=(",", ":")) + "\n")
    return 0 if result["complete"] else 1


if __name__ == "__main__":
    sys.exit(main())
