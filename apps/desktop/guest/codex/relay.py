"""The relay between the app and the official Codex app-server, one for each conversation and one
for the account.

Run by the daemon as `python3 -I -c <loader>`, which takes this program off its input; the files it
is made of are listed in `chat/codex/program.rs`, this one last. It joins the app-server that
listens on its usual socket, whoever started that, shakes hands, then passes on what each side says
until one of them is gone. A line without a `type` is an official message and goes through as it
is; one with a `type` is the app's own and ends here. Nothing that was said is ever written down
but to the app, and of an error only its kind.
"""

import contextlib
import json
import os
import re
import signal
import sys
import threading

# The service has no CODEX_HOME, whatever the account's terminals are told.
SOCKET = "~/.codex/app-server-control/app-server-control.sock"
HANDSHAKE_ID = "claude-manager-relay"
HANDSHAKE_TIMEOUT_S = 30
MAX_INIT_LINE = 1024 * 1024
MAX_VERSION = 64
SERVER_VERSION = re.compile(r"/([0-9][0-9A-Za-z.+-]{0,63})")
# What a conversation has no use for: who signs in is the account's own relay's to tell.
ACCOUNT_NOTICES = ("account/updated", "account/login/completed")
OPENING_METHODS = ("thread/start", "thread/resume", "thread/fork")
TURN_METHODS = ("turn/start", "review/start")
FOLDER_METHODS = (*OPENING_METHODS, *TURN_METHODS, "thread/settings/update")
TURN_MARKS = (b'"turn/started"', b'"turn/completed"')
WORKTREE_COMMANDS = (
    "repo_info",
    "list_worktrees",
    "worktree_status",
    "worktree_remove",
    "worktree_ignore",
    "worktree_release",
)
ANSWER_TIMEOUT_S = 3
TIDY_TIMEOUT_S = 4
TREE_TIMEOUT_S = 15
FLUSH_TIMEOUT_S = 5
# How long after nobody reads its output any more the end of its input may still take to come.
GONE_WAIT_S = 1

# What the bridge's worktrees.py, files.py and notes.py take from history.py. That one reads Claude
# Code's own records, which a Codex conversation has nothing to do with: here there are none.
REQUEST_ID = re.compile(r"[0-9a-z-]{1,40}")
SESSION_ID = re.compile(r"(?!)")
# bridge.py's: by the notes its bridges keep there of the account's `claude`s, worktrees.py knows
# which locks a stopped Linux left behind.
BASE = os.path.join(os.path.expanduser("~"), ".cache", "cm")


def config_home():
    return os.devnull


def project_folder(_cwd):
    return os.devnull


def summarize(_folder, _key):
    return None


class Failed(Exception):
    """Why there is no connection: `reason` is one of the app's words, `kind` says a little more."""

    def __init__(self, reason, kind):
        super().__init__(kind)
        self.reason = reason
        self.kind = kind


def parsed(data):
    """A message; None for anything else, which must not end the relay and the conversation with it."""
    try:
        message = json.loads(data)
    except (ValueError, RecursionError):
        return None
    return message if isinstance(message, dict) else None


def write_all(data):
    view = memoryview(data)
    while view:
        view = view[os.write(1, view) :]


class Relay:
    def __init__(self, init):
        self.is_account = init.get("role") == "account"
        version = init.get("version")
        self.version = version[:MAX_VERSION] if isinstance(version, str) and version else "0"
        self.images = Images(os.path.expanduser(init["images"]) if isinstance(init.get("images"), str) else None)
        self.leftovers = Leftovers(os.getcwd())
        self.tree = OwnTree(os.getcwd())
        # The worktree a new conversation is to begin in.
        self.wanted = init.get("worktree") if isinstance(init.get("worktree"), dict) else None
        self.ready = threading.Event()
        # What the app said before there was a server to tell.
        self.early, self.starting = [], threading.Lock()
        # The ids of what the app asked the server and that has no answer yet.
        self.unanswered, self.answered = set(), threading.Condition()
        # Those of them whose answer says where the conversation works.
        self.opening = set()
        # Held while an image is stored, and for good once they are removed.
        self.storing = threading.Lock()
        self.ending = threading.Lock()
        self.to_app = Outbox(write_all, app_line, self.app_is_gone)
        self.to_server = None

    def emit(self, message):
        self.to_app.put(encode(message))

    def app_is_gone(self):
        # Nobody reads any more: what is left to do is what it said last, and to clean up.
        threading.Timer(GONE_WAIT_S, self.finish).start()

    # The app-server's side.

    def serve(self):
        """Joins the app-server and passes on what it says until it is gone."""
        try:
            if self.wanted is not None:
                self.emit({"type": "worktree_opening"})
                self.emit(self.tree.open(self.wanted))
            link = self.join()
            with self.starting:
                for message, line in self.early:
                    self.pass_on(message, line)
                self.early.clear()
            while (data := link.read()) is not None:
                self.hear(data)
                self.to_app.put(data)
            last = {"type": "closed"}
        except NoWorktree as error:
            last = {"type": "failed", "reason": "worktree", "message": error.kind, "said": error.said}
        except Failed as error:
            last = {"type": "failed", "reason": error.reason, "message": error.kind}
        except Exception as error:
            last = {"type": "failed", "reason": "handshake", "message": type(error).__name__}
        self.settle(self.unanswered)
        self.finish(last)

    def join(self):
        try:
            link = join_server(os.path.expanduser(SOCKET))
        except NoServer as error:
            raise Failed("no_server", str(error)) from None
        except Refused as error:
            raise Failed("refused", str(error)) from None
        self.to_server = Outbox(link.write, bytes, link.close)
        link.on_ping = lambda data: self.to_server.put(client_frame(PONG_FRAME, data), is_urgent=True)
        self.shake_hands(link)
        return link

    def shake_hands(self, link):
        capabilities = {"experimentalApi": True}
        if not self.is_account:
            capabilities["optOutNotificationMethods"] = ACCOUNT_NOTICES
        client = {"name": "claude_manager", "title": "Claude Manager", "version": self.version}
        params = {"clientInfo": client, "capabilities": capabilities}
        self.say({"id": HANDSHAKE_ID, "method": "initialize", "params": params})
        # An app-server that says nothing is given up on by closing the connection under the read.
        limit = threading.Timer(HANDSHAKE_TIMEOUT_S, link.close)
        limit.daemon = True
        limit.start()
        early = []
        while True:
            data = link.read()
            if data is None:
                raise Failed("handshake", "closed")
            message = parsed(data)
            if message is not None and message.get("id") == HANDSHAKE_ID and "method" not in message:
                break
            early.append(data)
        limit.cancel()
        answer = message.get("result")
        if not isinstance(answer, dict):
            error = message.get("error")
            code = error.get("code") if isinstance(error, dict) else None
            raise Failed("handshake", f"error {code}" if type(code) is int else "error")
        self.say({"method": "initialized"})
        version = SERVER_VERSION.search(str(answer.get("userAgent")))
        home = answer.get("codexHome")
        self.emit(
            {
                "type": "ready",
                "version": version.group(1) if version else None,
                "home": home if isinstance(home, str) else None,
            }
        )
        for data in early:
            self.to_app.put(data)
        self.ready.set()

    def say(self, message):
        self.to_server.put(client_frame(TEXT_FRAME, encode(message)))

    def hear(self, data):
        # Of a notification, as most of what comes is, only these are of interest.
        if data.startswith(b'{"method"') and not any(mark in data for mark in TURN_MARKS):
            return
        message = parsed(data)
        if message is None:
            return
        if "method" in message:
            self.leftovers.hear(message)
        elif isinstance(message.get("id"), (str, int)):
            if message["id"] in self.opening:
                self.opening.discard(message["id"])
                self.follow(message.get("result"))
            self.settle({message["id"]})

    def follow(self, answer):
        """A conversation that is taken up goes on in a folder of its own, whatever the tab's is."""
        cwd = answer.get("cwd") if isinstance(answer, dict) else None
        if isinstance(cwd, str):
            self.leftovers.enter(cwd)
            if not self.tree.follow(cwd):
                self.emit({"type": "folder_gone"})

    def settle(self, answered):
        with self.answered:
            self.unanswered -= answered
            self.answered.notify_all()

    # The app's side.

    def take(self, line):
        """One line of the app's."""
        message = parsed(line)
        if message is None:
            return
        if "type" in message:
            self.obey(message)
            return
        with self.starting:
            if self.early or not self.ready.is_set():
                self.early.append((message, line))
                return
        self.pass_on(message, line)

    def pass_on(self, message, line):
        if message.get("method") in FOLDER_METHODS:
            params = message.get("params")
            cwd = params.get("cwd") if isinstance(params, dict) else None
            # Before the app-server hears of it: once it does, a command may run at any moment.
            if cwd is None:
                self.leftovers.look()
            else:
                self.leftovers.enter(cwd)
            if message["method"] in TURN_METHODS:
                self.tree.hold_again()
            elif message["method"] in OPENING_METHODS and isinstance(message.get("id"), (str, int)):
                self.opening.add(message["id"])
        if "method" in message and isinstance(message.get("id"), (str, int)):
            with self.answered:
                self.unanswered.add(message["id"])
        self.to_server.put(client_frame(TEXT_FRAME, line.strip()))

    def obey(self, command):
        kind = command["type"]
        if kind == "store_image":
            with self.storing:
                answer = self.images.store(command)
            if answer is not None:
                self.emit(answer)
        elif kind == "read_image":
            start_picture(self.emit, command)
        elif kind == "tidy":
            self.leftovers.tidy()
        elif kind == "list_files":
            start_file_list(self.emit, command)
        elif kind in ("notes_folder", "notes_member"):
            answer_notes(self.emit, command)
        elif kind in WORKTREE_COMMANDS:
            start_worktree(self.emit, command, self.way_out(command), lambda: (None, None))

    def way_out(self, command):
        """What a removal or a release waits for: that whoever is in the worktree for the tab is gone.
        With `wait` the tab closes. Then the relay itself goes as soon as it is asked."""
        is_own = command.get("wait") is True and command.get("path") == self.tree.path
        return self.tree.leave if is_own else lambda: False

    def listen(self):
        for line in iter(sys.stdin.buffer.readline, b""):
            try:
                self.take(line)
            except Exception as error:
                # One odd line must not end the conversation.
                only_the_kind(type(error))
        self.finish()

    def wait_for_answers(self):
        """The server drops what it was asked last, such as to end a command, once nobody is
        there any more to hear the answer."""
        if self.to_server.drain(ANSWER_TIMEOUT_S):
            with self.answered:
                self.answered.wait_for(lambda: not self.unanswered, ANSWER_TIMEOUT_S)

    def finish(self, last=None):
        """Says the last word, cleans up and ends the program: whoever comes first; anyone else
        waits here for the end."""
        self.ending.acquire()
        # Every step on its own: whatever one of them runs into, the program has to end.
        with contextlib.suppress(Exception):
            if last is None:
                self.wait_for_answers()
            else:
                # Urgent: with nobody reading there may be no room for it, ever.
                self.to_app.put(encode(last), is_urgent=True)
        with contextlib.suppress(Exception):
            for change in worktree_changes:
                change.join()
        with contextlib.suppress(Exception):
            self.leftovers.tidy()
            self.leftovers.finish(TIDY_TIMEOUT_S)
        with contextlib.suppress(Exception):
            self.tree.end(TREE_TIMEOUT_S)
        with contextlib.suppress(Exception):
            self.storing.acquire(timeout=TIDY_TIMEOUT_S)
            self.images.remove()
        with contextlib.suppress(Exception):
            self.to_app.drain(FLUSH_TIMEOUT_S)
        os._exit(0)


def only_the_kind(kind, *_):
    """What an error nobody expected leaves on the record: its kind, never what was in it."""
    print(f"relay: {kind.__name__}", file=sys.stderr, flush=True)


def end_on_signals(finish):
    """A handler runs on the main thread, and when the signal came just as that went back to its
    input, not before the next line: what wakes a thread of its own is a pipe."""
    woken, waker = os.pipe()
    os.set_blocking(waker, False)
    signal.set_wakeup_fd(waker)

    def wait():
        os.read(woken, 1)
        finish()

    threading.Thread(target=wait, daemon=True).start()
    for number in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(number, lambda *_: None)


def main():
    global TAB_FOLDER
    sys.excepthook = only_the_kind
    threading.excepthook = lambda failure: only_the_kind(failure.exc_type)
    init = json.loads(sys.stdin.buffer.readline(MAX_INIT_LINE))
    os.chdir(init["cwd"])
    TAB_FOLDER = os.getcwd()
    relay = Relay(init)
    end_on_signals(relay.finish)
    threading.Thread(target=relay.images.sweep, daemon=True).start()
    threading.Thread(target=relay.serve, daemon=True).start()
    relay.listen()


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        failure = {"type": "failed", "reason": "refused", "message": type(error).__name__}
        print(json.dumps(failure), flush=True)
        os._exit(1)
