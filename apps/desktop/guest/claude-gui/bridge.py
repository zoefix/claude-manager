"""One Claude tab's bridge inside Linux.

The desktop app starts it over its own SSH channel and speaks JSON lines on stdin and stdout;
the plugin loaded into that tab's `claude` reaches it as HTTP on a private Unix socket. Everything
here is bounded and ends with stdin. Nothing it receives runs on the host: the app only draws it.

At its start it also puts the plugin where an organization's managed settings can seat it ahead
of Claude Code's own security plugin (docs/organizations.md): the one step here that is root's.
"""

import base64
import contextlib
import fcntl
import hashlib
import hmac
import itertools
import json
import os
import re
import shutil
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import threading
import time

BASE = os.path.join(os.path.expanduser("~"), ".cache", "cm")
MAX_HEAD = 16 * 1024
MAX_BODY = 4 * 1024 * 1024
MAX_LINE = 1024 * 1024
# Half of a character: a surrogate without its pair, which UTF-8 cannot carry. JSON from the plugin
# may hold one where a text was cut inside a character, and writing it would fail the whole line.
LONE_SURROGATE = re.compile(r"[\ud800-\udfff]")
MAX_DENY_MESSAGE = 2000
MAX_ANSWER_LABEL = 2000
MAX_CONNECTIONS = 32
MAX_PENDING = 64
MAX_COMMANDS = 256
READ_TIMEOUT_S = 5
# Below the 30 seconds one `$.http.fetch` may last.
POLL_S = 20
# A request the plugin has not asked about for this long is waited for no more: the hook that
# asked was skipped at Claude Code's time limit, failed, or its `claude` ended. It is withdrawn as
# expired, and Claude Code asks in the terminal if it still runs. The plugin asks again at once
# after each poll, so only a hook that is gone leaves such a gap. A test may make it shorter.
UNWATCHED_S = 60
# How often the bridge looks for such requests. A look that comes far later than this means the
# whole Linux stood still meanwhile (the computer slept): nobody could ask, and nobody is blamed.
WATCH_EVERY_S = 5
# The expired requests an answer is still refused for by name.
MAX_EXPIRED = 256
# An answer handed to the plugin is kept this long and given again when the plugin asks again: the
# reply that carried it may have been lost on its way.
GIVEN_S = 60
MAX_GIVEN = 256
try:
    # A test waits less; nothing makes it wait longer.
    UNWATCHED_S = min(UNWATCHED_S, max(1, int(os.environ.get("CM_BRIDGE_UNWATCHED_S", ""))))
except ValueError:
    pass
STALE_S = 2 * 24 * 3600
MAX_IMAGE = 8 * 1024 * 1024
IMAGE_TYPES = ("png", "jpg", "jpeg", "gif", "webp")
FORWARDED_COMMANDS = (
    "submit",
    "abort",
    "own_words",
    "switch_effort",
    "switch_model",
    "usage",
    "context",
    "list_commands",
    "list_models",
    "set_ultracode",
    "read_task_output",
    "fill_prompt",
    "stop_task",
    "set_fast",
    "set_output_style",
    "read_modes",
    "reconnect_mcp",
)
FILL_MODES = ("replace", "append")
MAX_FILL_TEXT = 400000
MAX_ABORT_NOTE = 1000
MAX_TASK_ID = 256
MAX_STYLE_NAME = 100
# What `/model` takes from the view: an alias or a full id, never anything it would read as more.
MODEL_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._:\[\]-]{0,99}")
# What `/effort` takes from the view: a level by its one word. Which ones a model has is Claude
# Code's to say; Ultracode goes by its own command, and the view never hands the level back.
EFFORT_LEVEL = re.compile(r"[a-z][a-z0-9_-]{0,19}")
NOT_EFFORT_LEVELS = ("auto", "ultracode")
# Whom a sub-session can be with, as the app says it for the plugin's own tools: an agent's word,
# how many of them, and what is said of them all.
AGENT_NAME = re.compile(r"[a-z][a-z0-9_-]{0,19}")
MAX_AGENTS = 8
MAX_AGENTS_ABOUT = 2400
HISTORY_COMMANDS = ("list_sessions", "read_session", "read_image", "copy_session", "read_title")
WORKTREE_COMMANDS = (
    "repo_info",
    "list_worktrees",
    "worktree_status",
    "worktree_remove",
    "worktree_ignore",
    "worktree_release",
)
PLUGIN_TIERS = ("prepend", "user", "append", "builtin")
WORKTREE_BASES = ("fresh", "head")
MAX_PLUGIN_VERSION = 32
# `MAX_PLUGIN_DIRS` in the app: the account-level plugins a session loads at most.
MAX_ACCOUNT_PLUGINS = 32
DECISIONS = ("allow", "allow_session", "deny", "terminal")
# Why the plugin withdraws a request: a stop, its hook's time running out, a failed hook.
CANCEL_REASONS = ("aborted", "expired", "terminal")
# Requests the app itself answers, whichever pane is on screen: the terminal has no dialog for them.
APP_KINDS = ("session", "session_message", "session_model", "sessions")
# The CLI's own `permission_suggestions` (PermissionUpdate), as far as the view may be told of them.
MAX_SUGGESTIONS = 8
MAX_SUGGESTIONS_BYTES = 16 * 1024
MAX_SUGGESTION_ITEMS = 20
MAX_TOOL_NAME = 256
MAX_RULE_CONTENT = 2000
MAX_MODE = 32
MAX_DIRECTORY = 4096
RULE_UPDATES = ("addRules", "replaceRules", "removeRules")
DIRECTORY_UPDATES = ("addDirectories", "removeDirectories")
RULE_BEHAVIORS = ("allow", "deny", "ask")
DESTINATIONS = ("session", "localSettings", "projectSettings", "userSettings", "cliArg")

MARKETPLACE = "/usr/local/share/cm/marketplace"
MARKETPLACE_MANIFEST = """{
  "name": "claude-manager",
  "owner": { "name": "Claude Manager" },
  "description": "Claude Manager's own plugin. The desktop app rewrites this folder when a Claude tab opens.",
  "plugins": [
    {
      "name": "cm",
      "source": "./cm",
      "description": "Mirrors the session to the desktop chat view."
    }
  ]
}
"""
MAX_MARKETPLACE_ENTRIES = 256
# All the first line can carry: 8 Mi characters of four bytes each.
MAX_MARKETPLACE_BYTES = 32 * 1024 * 1024
MARKETPLACE_TIMEOUT_S = 30
# Root's part, given the staged copy, the folder it becomes and the copy's digest. The folder
# changes hands in two renames, so a session starting in between finds no plugin there, never
# half of one. The paths are arguments: nothing is ever written into this text. The monitoring
# helper writes the same folder; both hold the lock on `.lock` beside it while they do.
MARKETPLACE_SCRIPT = r"""set -eu
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
umask 022
stage=$1
dest=$2
digest=$3
for path in "$stage" "$dest"; do
    case $path in /*) ;; *) exit 2 ;; esac
done
# The tab's own folder may be one root cannot stand in.
cd /
parent=$(dirname "$dest")
if [ -L "$parent" ]; then exit 1; fi
mkdir -p "$parent"
chown root:root "$parent"
# Five digits also clear a set-group-ID bit the folder took from /usr/local.
chmod 00755 "$parent"
lock=$parent/.lock
if [ -L "$lock" ] || { [ -e "$lock" ] && [ ! -f "$lock" ]; }; then rm -rf "$lock"; fi
exec 9>>"$lock"
flock -w 10 9
rm -rf "$parent"/.marketplace.*
hold=$(mktemp -d "$parent/.marketplace.XXXXXX")
trap 'rm -rf "$hold"' EXIT
trap 'exit 1' HUP INT TERM
cp -R -P "$stage" "$hold/new"
if [ -n "$(find "$hold/new" ! -type d ! -type f)" ]; then exit 1; fi
chown -R root:root "$hold/new"
find "$hold/new" -type d -exec chmod 00755 {} +
find "$hold/new" -type f -exec chmod 00644 {} +
# The bridge removes the stage once it stops waiting; a copy taken meanwhile may be short.
[ -d "$stage" ]
if [ -e "$dest" ] || [ -L "$dest" ]; then mv "$dest" "$hold/old"; fi
if ! mv "$hold/new" "$dest"; then
    if [ -e "$hold/old" ] || [ -L "$hold/old" ]; then mv "$hold/old" "$dest"; fi
    exit 1
fi
printf '%s\n' "$digest" > "$hold/digest"
rm -rf "$dest.digest"
mv "$hold/digest" "$dest.digest"
"""


def wire_line(message):
    """One message as the app reads it: JSON on one line, always writable as UTF-8. A lone
    surrogate becomes U+FFFD, so one bad string never costs the line or the batch it came in."""
    return LONE_SURROGATE.sub("\ufffd", json.dumps(message, separators=(",", ":"), ensure_ascii=False))


class Bridge:
    def __init__(self, token):
        self.token = token.encode()
        self.state = threading.Condition()
        self.commands = []
        self.pending = {}
        # Per open request, when the plugin last asked for its answer, and how many of its polls
        # wait on it now.
        self.asked = {}
        self.waiters = {}
        # Requests withdrawn as expired, oldest first: an answer to one is refused, not dropped.
        self.expired = {}
        # Answers handed to the plugin and when, oldest first. Their requests are settled and in no
        # other table: nothing here counts as open.
        self.given = {}
        # The open requests the app answers whichever pane is on screen.
        self.app_requests = set()
        # Per open request, the indexes of the suggestions the view was shown.
        self.offered = {}
        self.view = "chat"
        self.next_id = 0
        self.greeted = False
        # How many plugins have said hello.
        self.greetings = 0
        # (pid, start) of the `claude` whose plugin last spoke here, None for what is not known.
        self.plugin = (None, None)
        # What the plugin's own tools say of the account's agents; None till the app says, as it
        # does only of an account that has had more than one.
        self.agents = None
        self.out = threading.Lock()
        self.slots = threading.BoundedSemaphore(MAX_CONNECTIONS)

    def emit(self, message):
        line = wire_line(message)
        if len(line) > MAX_LINE:
            line = json.dumps({"type": "dropped", "bytes": len(line)})
        with self.out:
            sys.stdout.write(line + "\n")
            sys.stdout.flush()

    def set_view(self, view, is_ending=False):
        """In the terminal, what the view asked goes to the CLI's own dialogs; the app's own
        requests wait for the app, unless the bridge is ending."""
        with self.state:
            self.view = view
            if view != "terminal":
                return
            if is_ending:
                self.given.clear()
            released = [
                key
                for key, value in self.pending.items()
                if value is None and (is_ending or key not in self.app_requests)
            ]
            for key in released:
                self.pending[key] = {"decision": "terminal"}
                self.offered.pop(key, None)
            self.state.notify_all()
        for key in released:
            self.emit({"type": "permission_cancel", "id": key})

    def forget(self, key):
        """With the state held: lets go of what is kept of an open request beside its answer."""
        self.offered.pop(key, None)
        self.app_requests.discard(key)
        self.asked.pop(key, None)
        self.waiters.pop(key, None)

    def is_unwatched(self, key, now):
        """With the state held: an open request nobody has asked about for `UNWATCHED_S`."""
        return self.waiters.get(key, 0) == 0 and now - self.asked.get(key, now) > UNWATCHED_S

    def expire(self, key):
        """With the state held: withdraws a request still waiting for an answer, which no answer
        reaches any more; the caller tells the app. False when it waits for none."""
        if key not in self.pending or self.pending[key] is not None:
            return False
        del self.pending[key]
        self.forget(key)
        self.remember_expired(key)
        self.state.notify_all()
        return True

    def remember_expired(self, key):
        """With the state held: an answer to `key` from now on is refused by name."""
        self.expired[key] = True
        while len(self.expired) > MAX_EXPIRED:
            del self.expired[next(iter(self.expired))]

    def tell_expired(self, key):
        self.emit({"type": "permission_cancel", "id": key, "reason": "expired"})

    def expire_unwatched(self, now=None):
        """Withdraws every request the plugin stopped asking about."""
        now = time.monotonic() if now is None else now
        with self.state:
            gone = [key for key, value in self.pending.items() if value is None and self.is_unwatched(key, now)]
            gone = [key for key in gone if self.expire(key)]
        for key in gone:
            self.tell_expired(key)
        return gone

    def take_answer(self, key):
        """With the state held: the answer to a request, None when there is none to give. It stays
        in `given` for a while and is given again. No id is ever used twice, so only the hook that
        opened the request can ask for it."""
        answer = self.pending.get(key)
        if answer is None:
            answer, _ = self.given.pop(key, (None, 0))
        else:
            del self.pending[key]
            self.forget(key)
        if answer is not None:
            self.given[key] = (answer, time.monotonic())
            while len(self.given) > MAX_GIVEN:
                del self.given[next(iter(self.given))]
        return answer

    def forget_given(self, now):
        """Lets go of every answer last handed over more than `GIVEN_S` ago."""
        with self.state:
            self.given = {key: (answer, at) for key, (answer, at) in self.given.items() if now - at <= GIVEN_S}

    def watch(self):
        """Runs `expire_unwatched` and `forget_given` every few seconds for as long as the bridge
        runs."""
        every = min(WATCH_EVERY_S, UNWATCHED_S / 2)
        last = time.monotonic()
        while True:
            time.sleep(every)
            now = time.monotonic()
            if now - last > 3 * every:
                with self.state:
                    for key in self.asked:
                        self.asked[key] = now
                    for key, (answer, _) in self.given.items():
                        self.given[key] = (answer, now)
            else:
                self.expire_unwatched(now)
                self.forget_given(now)
            last = now

    def answer(self, key, decision, answers=None, message=None, suggestion=None, label=None):
        """The person's word on an open request. `suggestion` names one the view was shown, and
        goes only with a plain allow; any other is dropped. An answer taken is told back as
        `answered`, with `label`, how the card's answer read: the log the daemon keeps of this
        bridge then shows the request settled when the app reads it again. One for a request that
        expired, or that nobody waits for any more (it expires now), is refused as
        `answer_refused`: nobody gets it, and the app must not take it as given. Any other answer
        to a request that is not open is dropped without a word."""
        if decision not in DECISIONS:
            return
        said = []
        with self.state:
            if self.pending.get(key, "") is None and self.is_unwatched(key, time.monotonic()):
                self.expire(key)
                said.append({"type": "permission_cancel", "id": key, "reason": "expired"})
            if self.pending.get(key, "") is None:
                offered = self.offered.pop(key, frozenset())
                if decision != "allow" or type(suggestion) is not int or suggestion not in offered:
                    suggestion = None
                self.pending[key] = {
                    "decision": decision,
                    "answers": answers,
                    "message": message,
                    "suggestion": suggestion,
                }
                self.app_requests.discard(key)
                self.state.notify_all()
                taken = {"type": "answered", "id": key, "decision": decision}
                if isinstance(label, str) and label:
                    taken["label"] = label[:MAX_ANSWER_LABEL]
                said.append(taken)
            elif key in self.expired:
                said.append({"type": "answer_refused", "id": key, "reason": "expired"})
        for line in said:
            self.emit(line)

    def queue_command(self, command):
        with self.state:
            if len(self.commands) < MAX_COMMANDS:
                self.commands.append(command)
                self.state.notify_all()

    def set_agents(self, command):
        """The account's agents, which the plugin hears as it says hello, and again when they
        change."""
        agents = checked_agents(command)
        if agents is None:
            return
        with self.state:
            if agents == self.agents:
                return
            self.agents = agents
            greeted = self.greeted
        if greeted:
            self.queue_command({"type": "session_agents", **agents})

    def open_permission(self, body):
        kind = body.get("kind", "permission")
        is_app = kind in APP_KINDS
        suggestions = [] if is_app else clean_suggestions(body.get("suggestions"))
        with self.state:
            self.next_id += 1
            key = str(self.next_id)
            if (self.view == "terminal" and not is_app) or len(self.pending) >= MAX_PENDING:
                return {"id": key, "decision": "terminal"}
            self.pending[key] = None
            if is_app:
                self.app_requests.add(key)
            self.offered[key] = frozenset(index for index, entry in enumerate(suggestions) if entry is not None)
            self.asked[key] = time.monotonic()
            self.waiters[key] = 0
        self.emit(
            {
                "type": "permission",
                "id": key,
                "kind": kind,
                "tool": body.get("tool"),
                "input": body.get("input"),
                "canRemember": body.get("canRemember") is True,
                "suggestions": suggestions,
            }
        )
        return {"id": key, "decision": "pending"}

    def wait_permission(self, key, wait_s=POLL_S):
        """Holds the plugin's poll until the request is answered, for `wait_s` at most (never past
        `POLL_S`): the plugin asks for less as its hook's time runs out. A request already
        answered gives the same answer again."""
        deadline = time.monotonic() + max(0, min(POLL_S, wait_s))
        with self.state:
            if key not in self.pending:
                return self.take_answer(key) or {"decision": "terminal"}
            self.waiters[key] = self.waiters.get(key, 0) + 1
            try:
                while self.pending.get(key, "") is None:
                    left = deadline - time.monotonic()
                    if left <= 0:
                        return {"decision": "pending"}
                    self.state.wait(left)
            finally:
                if key in self.waiters:
                    self.waiters[key] -= 1
                    self.asked[key] = time.monotonic()
            # Without an answer it was withdrawn while this poll waited.
            return self.take_answer(key) or {"decision": "terminal"}

    def cancel_permission(self, key, reason="aborted"):
        """The plugin withdraws a request: a stop (`aborted`), its hook's time running out
        (`expired`), or a hook that failed handing it to the terminal (`terminal`). An answer the
        bridge has, read before or not, is let go with a stop; otherwise the plugin gets it, as a
        poll would have given it, and goes on with it."""
        with self.state:
            is_open = self.pending.get(key, "") is None
            answer = None if is_open or reason == "aborted" else self.take_answer(key)
            if answer is None:
                self.pending.pop(key, None)
                self.given.pop(key, None)
                self.forget(key)
            if is_open and reason == "expired":
                self.remember_expired(key)
            self.state.notify_all()
        if is_open:
            told = {"type": "permission_cancel", "id": key}
            if reason != "terminal":
                told["reason"] = reason
            self.emit(told)
        return answer

    def wait_commands(self):
        """The next commands for the plugin. One that waits as another says hello goes without any:
        its `claude` may have ended, and what it took would be lost."""
        deadline = time.monotonic() + POLL_S
        with self.state:
            greetings = self.greetings
            while not self.commands and self.greetings == greetings:
                left = deadline - time.monotonic()
                if left <= 0:
                    break
                self.state.wait(left)
            if self.greetings != greetings:
                return {"commands": []}
            taken, self.commands = self.commands, []
        return {"commands": taken}

    def greet(self, body):
        """The plugin's first words. Where it says it sits decides how the next tab starts."""
        plugin, tier, managed = body.get("plugin"), body.get("tier"), body.get("managed")
        base = body.get("baseRef")
        if not isinstance(plugin, str) or len(plugin) > MAX_PLUGIN_VERSION:
            plugin = None
        if not isinstance(tier, str) or tier not in PLUGIN_TIERS:
            tier = None
        with self.state:
            self.greeted = True
            self.greetings += 1
            self.state.notify_all()
        if tier in ("prepend", "append"):
            set_seated(True)
        elif tier == "user":
            set_seated(False)
        self.emit(
            {
                "type": "hello",
                "protocol": body.get("protocol"),
                "cli": body.get("cli"),
                "model": body.get("model"),
                "effort": body.get("effort"),
                "session": body.get("session"),
                "plugin": plugin,
                "tier": tier,
                "managed": managed if isinstance(managed, bool) else None,
                "baseRef": base if base in WORKTREE_BASES else None,
            }
        )

    def note_plugin(self, pid):
        """Keeps who the plugin's `claude` is. Its start goes with its pid: the lock it puts on its
        worktree names both, which no later process with the same pid can match. A note of it stays
        in the account's home, for the locks it leaves when this Linux is stopped under it."""
        known, start = self.plugin
        if pid is not None and (pid != known or start is None):
            self.plugin = (pid, process_start(pid))
            start_claude_note(self.plugin)

    def is_plugin_alive(self):
        """Whether the `claude` whose plugin last spoke here still runs. No when none ever did."""
        pid = self.plugin[0]
        if pid is None:
            return False
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False
        except OSError:
            pass
        return True

    def route(self, method, path, body, query=""):
        if method == "POST" and path == "/hello" and isinstance(body, dict):
            self.greet(body)
            agents = self.agents
            return {"ok": True} if agents is None else {"ok": True, "sessionAgents": agents}
        if method == "POST" and path == "/events" and isinstance(body, list):
            for event in body:
                self.emit({"type": "event", "event": event})
            return {"ok": True}
        if method == "POST" and path == "/permission" and isinstance(body, dict):
            return self.open_permission(body)
        if method == "GET" and path == "/commands":
            return self.wait_commands()
        match = re.fullmatch(r"/permission/(\d+)(/cancel)?", path)
        if match and method == "GET" and not match.group(2):
            return self.wait_permission(match.group(1), wait_of(query))
        if match and method == "POST" and match.group(2):
            reason = body.get("reason") if isinstance(body, dict) else None
            taken = self.cancel_permission(match.group(1), reason if reason in CANCEL_REASONS else "aborted")
            return taken if taken is not None else {"ok": True}
        return None

    def is_authorized(self, headers):
        given = headers.get("authorization", "")
        return given.startswith("Bearer ") and hmac.compare_digest(given[7:].encode(), self.token)

    def serve_connection(self, connection):
        try:
            connection.settimeout(READ_TIMEOUT_S)
            status, answer = self.handle(connection)
            payload = json.dumps(answer).encode()
            head = f"HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {len(payload)}\r\n\r\n"
            connection.sendall(head.encode() + payload)
        except (OSError, ValueError):
            pass
        finally:
            connection.close()
            self.slots.release()

    def handle(self, connection):
        data = b""
        while b"\r\n\r\n" not in data:
            piece = connection.recv(65536)
            if not piece or len(data) > MAX_HEAD:
                return 400, {"error": "bad request"}
            data += piece
        head, _, rest = data.partition(b"\r\n\r\n")
        lines = head.decode("utf-8", "replace").split("\r\n")
        parts = lines[0].split(" ")
        if len(parts) != 3:
            return 400, {"error": "bad request"}
        headers = {}
        for line in lines[1:]:
            name, _, value = line.partition(":")
            headers[name.strip().lower()] = value.strip()
        if not self.is_authorized(headers):
            return 401, {"error": "unauthorized"}
        # Only the plugin holds the token, so this is the tab's `claude`.
        self.note_plugin(peer_pid(connection))
        length = int(headers.get("content-length", "0"))
        if length < 0 or length > MAX_BODY:
            return 413, {"error": "too large"}
        while len(rest) < length:
            piece = connection.recv(65536)
            if not piece:
                return 400, {"error": "bad request"}
            rest += piece
        body = json.loads(rest[:length]) if length else None
        path, _, query = parts[1].partition("?")
        answer = self.route(parts[0], path, body, query)
        return (200, answer) if answer is not None else (404, {"error": "not found"})

    def serve(self, server):
        while True:
            connection, _ = server.accept()
            if not self.slots.acquire(blocking=False):
                connection.close()
                continue
            threading.Thread(target=self.serve_connection, args=(connection,), daemon=True).start()


def wait_of(query):
    """How long a poll may be held, from its `wait=<milliseconds>`; `POLL_S` without one."""
    for pair in query.split("&"):
        name, _, value = pair.partition("=")
        if name == "wait" and value.isdigit() and len(value) <= 9:
            return int(value) / 1000
    return POLL_S


def peer_pid(connection):
    """The process at the other end of a connection, where the platform tells: Linux does."""
    option = getattr(socket, "SO_PEERCRED", None)
    if option is None:
        return None
    try:
        credentials = connection.getsockopt(socket.SOL_SOCKET, option, struct.calcsize("3i"))
        pid = struct.unpack("3i", credentials)[0]
    except (OSError, struct.error):
        return None
    return pid if pid > 0 else None


def is_text(value, longest, shortest=0):
    return isinstance(value, str) and shortest <= len(value) <= longest


def is_plain_text(value, longest):
    return is_text(value, longest, 1) and not UNPRINTABLE.search(value)


def checked_agents(command):
    """Whom a sub-session can be with, each by its one word, and what is said of them; neither
    once there is no more choice, None for what says nothing of it."""
    agents, about = command.get("agents"), command.get("about")
    if agents == [] and about == "":
        return {"agents": [], "about": ""}
    if not isinstance(agents, list) or not 1 <= len(agents) <= MAX_AGENTS:
        return None
    if not all(isinstance(agent, str) and AGENT_NAME.fullmatch(agent) for agent in agents):
        return None
    return {"agents": agents, "about": about} if is_plain_text(about, MAX_AGENTS_ABOUT) else None


def checked_forward(command):
    """What the plugin gets of a command from the app; None for one that is dropped. Those that
    wait on the terminal or switch a mode carry only the fields they name, each checked; the
    others go as they came."""
    kind = command.get("type")
    if kind == "read_modes":
        return {"type": kind}
    if kind == "abort" and "note" in command and not is_text(command["note"], MAX_ABORT_NOTE, 1):
        return {"type": kind}
    if kind == "own_words":
        text = command.get("text")
        return {"type": kind, "text": text} if is_text(text, MAX_FILL_TEXT, 1) else None
    if kind not in (
        "fill_prompt",
        "stop_task",
        "set_fast",
        "set_output_style",
        "switch_model",
        "switch_effort",
        "reconnect_mcp",
    ):
        return command
    request = command.get("requestId")
    if not isinstance(request, str) or not REQUEST_ID.fullmatch(request):
        return None
    if kind == "fill_prompt":
        text, mode = command.get("text"), command.get("mode")
        fields = {"text": text, "mode": mode} if is_text(text, MAX_FILL_TEXT, 1) and mode in FILL_MODES else None
        if fields is not None and "over" in command:
            fields = {**fields, "over": command["over"]} if is_text(command["over"], MAX_FILL_TEXT, 1) else None
    elif kind == "stop_task":
        task = command.get("task")
        fields = {"task": task} if is_plain_text(task, MAX_TASK_ID) else None
    elif kind == "set_fast":
        is_on = command.get("isOn")
        fields = {"isOn": is_on} if type(is_on) is bool else None
    elif kind == "switch_model":
        model = command.get("model")
        fields = {"model": model} if isinstance(model, str) and MODEL_NAME.fullmatch(model) else None
    elif kind == "switch_effort":
        level = command.get("level")
        is_level = isinstance(level, str) and EFFORT_LEVEL.fullmatch(level) and level not in NOT_EFFORT_LEVELS
        fields = {"level": level} if is_level else None
    elif kind == "reconnect_mcp":
        server = command.get("server")
        fields = {"server": server} if is_mcp_name(server) else None
    else:
        name = command.get("name")
        fields = {"name": name} if is_plain_text(name, MAX_STYLE_NAME) else None
    return None if fields is None else {"type": kind, "requestId": request, **fields}


def is_short_list(value):
    return isinstance(value, list) and 1 <= len(value) <= MAX_SUGGESTION_ITEMS


def clean_rule(rule):
    if not isinstance(rule, dict) or not is_text(rule.get("toolName"), MAX_TOOL_NAME, 1):
        return None
    cleaned = {"toolName": rule["toolName"]}
    if "ruleContent" in rule:
        if not is_text(rule["ruleContent"], MAX_RULE_CONTENT):
            return None
        cleaned["ruleContent"] = rule["ruleContent"]
    return cleaned


def clean_suggestion(entry):
    """One permission update as the CLI shapes it, with nothing else in it; None if it is not one."""
    if not isinstance(entry, dict) or entry.get("destination") not in DESTINATIONS:
        return None
    kind = entry.get("type")
    if kind in RULE_UPDATES:
        rules = entry.get("rules")
        if entry.get("behavior") not in RULE_BEHAVIORS or not is_short_list(rules):
            return None
        cleaned = [clean_rule(rule) for rule in rules]
        if None in cleaned:
            return None
        return {"type": kind, "rules": cleaned, "behavior": entry["behavior"], "destination": entry["destination"]}
    if kind == "setMode":
        if not is_text(entry.get("mode"), MAX_MODE, 1):
            return None
        return {"type": kind, "mode": entry["mode"], "destination": entry["destination"]}
    if kind in DIRECTORY_UPDATES:
        directories = entry.get("directories")
        if not is_short_list(directories) or not all(is_text(path, MAX_DIRECTORY) for path in directories):
            return None
        return {"type": kind, "directories": list(directories), "destination": entry["destination"]}
    return None


def clean_suggestions(raw):
    """The first suggestions of a request, each checked in its place: one that fails is None, so
    an answer's index still names the CLI's own entry. Too large as a whole, none at all."""
    if not isinstance(raw, list):
        return []
    cleaned = [clean_suggestion(entry) for entry in raw[:MAX_SUGGESTIONS]]
    text = json.dumps(cleaned, separators=(",", ":"), ensure_ascii=False)
    return cleaned if len(text.encode("utf-8", "surrogatepass")) <= MAX_SUGGESTIONS_BYTES else []


def ensure_private_base():
    os.makedirs(BASE, mode=0o700, exist_ok=True)
    info = os.lstat(BASE)
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid():
        raise OSError(f"{BASE} is not a private folder")
    os.chmod(BASE, 0o700)


def is_listening(path):
    """Whether a bridge still serves this socket. Its time is when it was bound, however long its
    tab has been open, so only a bridge that no longer answers has left it behind."""
    probe = socket.socket(socket.AF_UNIX)
    probe.settimeout(1)
    try:
        probe.connect(path)
        return True
    except OSError:
        return False
    finally:
        probe.close()


def remove_stale():
    """Removes what bridges that are gone left behind: their socket, rendezvous and images. A live
    bridge's are kept at any age; the plugin of its `claude` reaches it by that socket's path."""
    now = time.time()
    live = {}
    for name in os.listdir(BASE):
        path = os.path.join(BASE, name)
        try:
            if not name.startswith("s-") or now - os.lstat(path).st_mtime <= STALE_S:
                continue
            session = re.match(r"s-([0-9a-f]{16,64})", name)
            if session:
                own = session.group(1)
                if own not in live:
                    live[own] = is_listening(os.path.join(BASE, f"s-{own}.sock"))
                if live[own]:
                    continue
            if os.path.isdir(path) and not os.path.islink(path):
                shutil.rmtree(path, ignore_errors=True)
            else:
                os.unlink(path)
        except OSError:
            pass


def plugin_path(relative):
    """A plugin file's place as path parts; one that could leave the plugin's folder is refused."""
    parts = relative.split("/")
    if relative.startswith("/") or ".." in parts:
        raise ValueError("bad plugin path")
    return parts


def install_plugin(files):
    digest = hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()[:24]
    target = os.path.join(BASE, f"plugin-{digest}")
    if os.path.isdir(target):
        return target
    temporary = tempfile.mkdtemp(prefix="install-", dir=BASE)
    try:
        for relative, content in files.items():
            path = os.path.join(temporary, *plugin_path(relative))
            os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
            with open(path, "w", encoding="utf-8") as file:
                file.write(content)
        os.rename(temporary, target)
    except OSError:
        shutil.rmtree(temporary, ignore_errors=True)
        # Tabs opened together write the same files; the first rename wins and the rest find it done.
        if not os.path.isdir(target):
            raise
    except BaseException:
        shutil.rmtree(temporary, ignore_errors=True)
        raise
    return target


def install_account_plugins(given):
    """The folders of the account-level plugins `init` gave, each written as `install_plugin` writes
    the app's own; one that cannot be written is left out, and the session starts without it."""
    folders = []
    for files in given[:MAX_ACCOUNT_PLUGINS] if isinstance(given, list) else []:
        if not isinstance(files, dict) or not all(isinstance(text, str) for text in files.values()):
            continue
        try:
            folder = install_plugin(files)
        except (OSError, ValueError):
            continue
        if folder not in folders:
            folders.append(folder)
    return folders


def marketplace_tree(files):
    """What the marketplace folder holds, as {path: bytes}: its manifest, and the plugin in cm/."""
    tree = {".claude-plugin/marketplace.json": MARKETPLACE_MANIFEST.encode()}
    for relative, content in files.items():
        # The same file `install_plugin` writes for this name.
        parts = [part for part in plugin_path(relative) if part not in ("", ".")]
        path = "/".join(["cm"] + parts)
        if not parts or path in tree or not isinstance(content, str):
            raise ValueError("bad plugin file")
        tree[path] = content.encode()
    return tree


def tree_entries(tree):
    """Every folder (None) and file (the SHA-256 of what it holds) of a tree, by path."""
    entries = {}
    for path, content in tree.items():
        parts = path.split("/")
        for depth in range(1, len(parts)):
            entries["/".join(parts[:depth]) + "/"] = None
        entries[path] = hashlib.sha256(content).hexdigest()
    return entries


def entries_digest(entries):
    """One digest for a tree. Each install leaves it beside the folder, and an untouched folder
    is known by it later, so the way it is made has to stay."""
    listing = json.dumps(sorted(entries.items()), separators=(",", ":"))
    return hashlib.sha256(listing.encode()).hexdigest()


def read_entries(root, owner):
    """What a folder holds, as `tree_entries` tells it. None unless it is just what an install
    leaves: folders 0755 and files 0644, all `owner`'s, with no link or anything else among them."""
    into = os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY
    found = {}
    left = MAX_MARKETPLACE_BYTES

    def expect(info, mode):
        if info.st_mode != mode or info.st_uid != owner:
            raise ValueError("not as installed")

    def read_folder(descriptor, prefix):
        nonlocal left
        try:
            expect(os.fstat(descriptor), stat.S_IFDIR | 0o755)
            with os.scandir(descriptor) as listing:
                names = [entry.name for entry in itertools.islice(listing, MAX_MARKETPLACE_ENTRIES + 1)]
            for name in names:
                if len(found) >= MAX_MARKETPLACE_ENTRIES:
                    raise ValueError("too many entries")
                if stat.S_ISDIR(os.stat(name, dir_fd=descriptor, follow_symlinks=False).st_mode):
                    found[f"{prefix}{name}/"] = None
                    read_folder(os.open(name, into, dir_fd=descriptor), f"{prefix}{name}/")
                    continue
                plain = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=descriptor)
                with os.fdopen(plain, "rb") as file:
                    expect(os.fstat(plain), stat.S_IFREG | 0o644)
                    content = file.read(left + 1)
                left -= len(content)
                if left < 0:
                    raise ValueError("too large")
                found[prefix + name] = hashlib.sha256(content).hexdigest()
        finally:
            os.close(descriptor)

    try:
        read_folder(os.open(root, into), "")
    except (OSError, ValueError):
        return None
    return found


def read_stamp(path):
    """The digest the last install left beside the folder: None without one, "" when unreadable."""
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except FileNotFoundError:
        return None
    except OSError:
        return ""
    try:
        if not stat.S_ISREG(os.fstat(descriptor).st_mode):
            return ""
        return os.read(descriptor, 128).decode("ascii", "replace").strip()
    except OSError:
        return ""
    finally:
        os.close(descriptor)


def write_tree(folder, tree):
    for path, content in tree.items():
        place = os.path.join(folder, *path.split("/"))
        os.makedirs(os.path.dirname(place), mode=0o700, exist_ok=True)
        descriptor = os.open(place, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
        with os.fdopen(descriptor, "wb") as file:
            file.write(content)


def lock_marketplace():
    """One install at a time: tabs opened together would each write the folder, and each would
    take the one before it for a change somebody made. Answers the lock, and whether another
    bridge held it first."""
    path = os.path.join(BASE, "marketplace.lock")
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    deadline = time.monotonic() + MARKETPLACE_TIMEOUT_S
    has_waited = False
    try:
        while True:
            try:
                fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
                return descriptor, has_waited
            except BlockingIOError:
                if time.monotonic() > deadline:
                    raise
                has_waited = True
                time.sleep(0.05)
    except BaseException:
        os.close(descriptor)
        raise


def replace_marketplace(tree, wanted, target, run_as_root, owner):
    """With the lock held: writes the folder unless a bridge ahead just did, and says which it was."""
    found = read_entries(target, owner)
    if found == wanted:
        return "current"
    stamp = read_stamp(f"{target}.digest")
    stage = tempfile.mkdtemp(prefix="s-marketplace-", dir=BASE)
    try:
        write_tree(stage, tree)
        is_written = run_as_root([stage, target, entries_digest(wanted)])
        if not is_written or read_entries(target, owner) != wanted:
            return "unavailable"
    finally:
        shutil.rmtree(stage, ignore_errors=True)
    is_untouched = stamp is None or (found is not None and stamp == entries_digest(found))
    return "installed" if is_untouched else "repaired"


def install_marketplace(files, target, run_as_root, owner=0):
    """Makes `target` hold the plugin as a marketplace of one, and answers what `ready` says of it.

    The folder is to be `owner`'s, root's, so the writing is left to `run_as_root`, which gets the
    staged copy, the folder and the copy's digest. A session goes on whatever happens here: this
    never raises.
    """
    try:
        tree = marketplace_tree(files)
        wanted = tree_entries(tree)
        if read_entries(target, owner) == wanted:
            return "current"
        lock, has_waited = lock_marketplace()
        try:
            if has_waited:
                # The bridge ahead ran the same script over the same files: once more would end the same.
                return "current" if read_entries(target, owner) == wanted else "unavailable"
            return replace_marketplace(tree, wanted, target, run_as_root, owner)
        finally:
            os.close(lock)
    except Exception:
        return "unavailable"


def run_as_root(arguments):
    """Runs the marketplace's script as root and tells whether all of it was done.

    Only root can signal what sudo started, so root's own `timeout` ends a run that hangs; the
    wait here is for a sudo that never gets as far as that.
    """
    limit = ["timeout", "-k", "5", "20"]
    command = ["sudo", "-n", *limit, "/bin/sh", "-c", MARKETPLACE_SCRIPT, "cm-marketplace", *arguments]
    quiet = subprocess.DEVNULL
    try:
        process = subprocess.Popen(command, stdin=quiet, stdout=quiet, stderr=quiet)
    except OSError:
        return False
    try:
        return process.wait(MARKETPLACE_TIMEOUT_S) == 0
    except subprocess.TimeoutExpired:
        try:
            process.kill()
        except OSError:
            pass
        return False


def is_seated():
    """Whether the plugin last said the organization seats it. `claude` then starts without
    `--plugin-dir`, which managed settings would only block."""
    try:
        return stat.S_ISREG(os.lstat(os.path.join(BASE, "seated")).st_mode)
    except OSError:
        return False


def set_seated(is_on):
    path = os.path.join(BASE, "seated")
    try:
        if is_on:
            os.close(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW, 0o600))
        else:
            os.unlink(path)
    except OSError:
        pass


def save_image(bridge, session, command):
    """Writes a pasted image where the CLI can attach it; the name never comes from the sender."""
    key = str(command.get("id", ""))
    kind = str(command.get("ext", "")).lower()
    try:
        if not re.fullmatch(r"[0-9a-z-]{1,40}", key) or kind not in IMAGE_TYPES:
            raise ValueError("bad image request")
        data = base64.b64decode(command.get("data", ""), validate=True)
        if not data or len(data) > MAX_IMAGE:
            raise ValueError("bad image size")
        folder = os.path.join(BASE, f"s-{session}-images")
        os.makedirs(folder, mode=0o700, exist_ok=True)
        path = os.path.join(folder, f"{key}.{kind}")
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
        with os.fdopen(descriptor, "wb") as file:
            file.write(data)
        bridge.emit({"type": "image_saved", "id": key, "path": path})
    except (OSError, ValueError, TypeError) as error:
        bridge.emit({"type": "image_failed", "id": key, "reason": str(error)[:200]})


def is_claimed(claim):
    """Whether the CLI already wrote the conversation the app means to start under `claim`: in the
    folder, or in one of its repository's worktrees. The app then takes it up instead of starting
    a second conversation under that id."""
    if not isinstance(claim, str) or not SESSION_ID.fullmatch(claim):
        return False
    try:
        return holds_session(session_folder(claim), claim)
    except (OSError, ValueError):
        return False


def cli_version():
    try:
        run = subprocess.run(
            ["claude", "--version"], capture_output=True, text=True, timeout=15, stdin=subprocess.DEVNULL
        )
    except (OSError, subprocess.SubprocessError):
        return None
    match = re.match(r"\d+\.\d+\.\d+", run.stdout.strip())
    return match.group(0) if match else None


def main():
    init = json.loads(sys.stdin.readline(8 * 1024 * 1024))
    session = init["session"]
    if not re.fullmatch(r"[0-9a-f]{16,64}", session):
        raise ValueError("bad session id")
    ensure_private_base()
    remove_stale()
    plugin = install_plugin(init["files"])
    account_plugins = install_account_plugins(init.get("accountPlugins"))
    marketplace = install_marketplace(init["files"], MARKETPLACE, run_as_root)
    path = os.path.join(BASE, f"s-{session}.sock")
    rendezvous = os.path.join(BASE, f"s-{session}.json")
    server = socket.socket(socket.AF_UNIX)
    server.bind(path)
    os.chmod(path, 0o600)
    server.listen(MAX_CONNECTIONS)
    descriptor = os.open(rendezvous, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(descriptor, "w") as file:
        json.dump({"socket": path, "token": init["token"]}, file)
    bridge = Bridge(init["token"])
    threading.Thread(target=bridge.serve, args=(server,), daemon=True).start()
    threading.Thread(target=bridge.watch, daemon=True).start()
    was_seated = is_seated()
    bridge.emit(
        {
            "type": "ready",
            "pluginDir": None if was_seated else plugin,
            # Managed settings that seat the app's plugin would refuse these as they would its folder.
            "pluginDirs": [] if was_seated else account_plugins,
            "rendezvous": rendezvous,
            "cli": cli_version(),
            "marketplace": marketplace,
            "claimed": is_claimed(init.get("claim")),
        }
    )
    start_notes_sweep()
    try:
        for line in sys.stdin:
            # A line that isn't a JSON object is no command; it must not end the bridge, and the
            # chat with it.
            try:
                command = json.loads(line)
            except ValueError:
                continue
            if not isinstance(command, dict):
                continue
            kind = command.get("type")
            if kind == "view":
                bridge.set_view(command.get("view"))
            elif kind == "answer":
                answers = command.get("answers")
                message = command.get("message")
                bridge.answer(
                    str(command.get("id")),
                    command.get("decision"),
                    answers if isinstance(answers, dict) else None,
                    message[:MAX_DENY_MESSAGE] if isinstance(message, str) else None,
                    command.get("suggestion"),
                    command.get("label"),
                )
            elif kind == "session_agents":
                bridge.set_agents(command)
            elif kind == "image":
                save_image(bridge, session, command)
            elif kind in HISTORY_COMMANDS:
                start_history(bridge.emit, command)
            elif kind in WORKTREE_COMMANDS:
                start_worktree(bridge.emit, command, bridge.is_plugin_alive, lambda: bridge.plugin)
            elif kind == "list_files":
                start_file_list(bridge.emit, command)
            elif kind in ("notes_folder", "notes_member"):
                answer_notes(bridge.emit, command)
            elif kind == "read_mcp":
                # What the configuration names goes with it; nothing of the app's own does.
                start_mcp_read(bridge)
            elif kind in FORWARDED_COMMANDS:
                forwarded = checked_forward(command)
                if forwarded is not None:
                    bridge.queue_command(forwarded)
    finally:
        # Started without its folder and never heard from: the organization seats it no more.
        if was_seated and not bridge.greeted:
            set_seated(False)
        # What was still asked is withdrawn, though a closed channel takes no word of it.
        with contextlib.suppress(OSError):
            bridge.set_view("terminal", is_ending=True)
        for leftover in (path, rendezvous):
            try:
                os.unlink(leftover)
            except OSError:
                pass
        shutil.rmtree(os.path.join(BASE, f"s-{session}-images"), ignore_errors=True)
        release_left_worktrees(bridge.is_plugin_alive, lambda: bridge.plugin)


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        print(json.dumps({"type": "failed", "reason": f"{type(error).__name__}: {error}"[:300]}), flush=True)
        sys.exit(1)
