"""Clients of `codex app-server`: over its pipes, and over a WebSocket on a Unix socket."""
import base64
import json
import os
import socket
import struct
import subprocess
import threading
import time

# How long what has to come may take, on a busy computer too. What must not come is given a short time of its own.
PATIENCE = 90


def in_vain(seconds):
    """For scenes.py: what goes wrong after this may only have been too slow."""
    if seconds >= PATIENCE:
        print(f"LATE  nothing in {seconds} s", flush=True)


def until(fine, seconds=PATIENCE):
    """Whether it came to be so in time."""
    end = time.monotonic() + seconds
    while not fine():
        if time.monotonic() > end:
            in_vain(seconds)
            return False
        time.sleep(0.05)
    return True


def listens(path):
    """Whether somebody does behind this socket."""
    with socket.socket(socket.AF_UNIX) as one:
        return one.connect_ex(path) == 0


class Client:
    """Requests, answers, notifications and questions of one connection, all kept in order."""

    def __init__(self, name, record):
        self.name = name
        self.record = record
        self.count = 0
        self.answers = {}
        self.notes = []  # notifications and the server's own requests
        self.open = []  # the server's requests nobody has answered yet
        self.changed = threading.Condition()
        self.gone = False

    def write(self, data):
        raise NotImplementedError

    def send(self, message):
        self.record(self.name, "client", message)
        self.write(message)

    def heard(self, message):
        self.record(self.name, "server", message)
        with self.changed:
            if "method" in message:
                self.notes.append(message)
                if "id" in message:
                    self.open.append(message)
            else:
                self.answers[message["id"]] = message
            self.changed.notify_all()

    def closed(self):
        with self.changed:
            self.gone = True
            self.changed.notify_all()

    def wait(self, find, seconds=PATIENCE):
        """What `find` gives once it gives something, or its last word when nothing came in time."""
        with self.changed:
            self.changed.wait_for(lambda: find() or self.gone, seconds)
            found = find()
        if not found and not self.gone:
            in_vain(seconds)
        return found

    def ask(self, method, params=None):
        self.count += 1
        number = self.count
        self.send({"id": number, "method": method, "params": params if params is not None else {}})
        self.wait(lambda: number in self.answers)
        return self.answers.pop(number, {"error": {"code": 0, "message": f"no answer to {method}"}})

    def result(self, method, params=None):
        answer = self.ask(method, params)
        if "error" in answer:
            raise RuntimeError(f"{method}: {answer['error']}")
        return answer["result"]

    def hello(self, experimental=True, **capabilities):
        capabilities = {"experimentalApi": experimental, **capabilities}
        info = {"name": "offline_lab", "title": "Offline lab", "version": "0"}
        answer = self.ask("initialize", {"clientInfo": info, "capabilities": capabilities})
        self.send({"method": "initialized"})
        return answer

    def mark(self):
        return len(self.notes)

    def until(self, method, since=0, timeout=PATIENCE, where=None):
        """The first notification of this name after `since`, or None when none came in time."""
        def find():
            for note in self.notes[since:]:
                if note["method"] == method and (where is None or where(note["params"])):
                    return note
            return None
        return self.wait(find, timeout)

    def question(self, timeout=PATIENCE):
        """The next request the server makes of us, or None."""
        return self.open.pop(0) if self.wait(lambda: self.open, timeout) else None

    def question_or(self, done, timeout=PATIENCE):
        """The next request the server makes of us, or None once `done()` is true or time is up."""
        self.wait(lambda: self.open or done(), timeout)
        return self.open.pop(0) if self.open else None

    def answer(self, question, result):
        self.send({"id": question["id"], "result": result})


class Pipes(Client):
    """One `codex app-server` of our own."""

    def __init__(self, name, record, args=(), env=None, log=None):
        super().__init__(name, record)
        self.program = subprocess.Popen(
            ["codex", *args, "app-server"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=log or subprocess.DEVNULL, env={**os.environ, **(env or {})}, text=True, bufsize=1)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.program.stdout:
            self.heard(json.loads(line))
        self.closed()

    def write(self, message):
        self.program.stdin.write(json.dumps(message) + "\n")
        self.program.stdin.flush()

    def end(self):
        if not self.program.stdin.closed:
            self.program.stdin.close()
        try:
            self.program.wait(5)
        except subprocess.TimeoutExpired:
            self.program.kill()


class Socket(Client):
    """One connection to an app-server that listens on a Unix socket."""

    def __init__(self, name, record, path):
        super().__init__(name, record)
        end = time.monotonic() + PATIENCE
        while True:
            self.socket = socket.socket(socket.AF_UNIX)
            try:
                self.socket.connect(path)
                break
            except OSError:
                self.socket.close()
                if time.monotonic() > end:
                    raise
                time.sleep(0.05)
        self.file = self.socket.makefile("rb")
        key = base64.b64encode(os.urandom(16)).decode()
        self.socket.sendall((
            "GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
        self.status = self.file.readline().decode().strip()
        while self.file.readline().strip():
            pass
        threading.Thread(target=self.read, daemon=True).start()

    def frames(self):
        whole = b""
        while True:
            head = self.file.read(2)
            if len(head) < 2:
                return
            code, size = head[0] & 15, head[1] & 127
            if size == 126:
                size = struct.unpack(">H", self.file.read(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self.file.read(8))[0]
            data = self.file.read(size)
            if code == 9:
                self.frame(10, data)
            elif code in (0, 1, 2):
                whole += data
                if head[0] & 128:
                    yield whole
                    whole = b""

    def read(self):
        try:
            for data in self.frames():
                self.heard(json.loads(data))
        except (OSError, ValueError):
            pass
        self.closed()

    def frame(self, code, data):
        mask, size = os.urandom(4), len(data)
        if size < 126:
            length = bytes([128 | size])
        elif size < 65536:
            length = bytes([254]) + struct.pack(">H", size)
        else:
            length = bytes([255]) + struct.pack(">Q", size)
        masked = bytes(byte ^ mask[at % 4] for at, byte in enumerate(data))
        self.socket.sendall(bytes([128 | code]) + length + mask + masked)

    def write(self, message):
        self.frame(1, json.dumps(message).encode())

    def end(self):
        """Leaves without a goodbye, as a client that was killed would."""
        try:
            self.socket.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.socket.close()
