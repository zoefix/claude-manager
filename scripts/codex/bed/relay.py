"""Our relay between a scene and the real app-server: the app's own (`apps/desktop/guest/codex`),
run and spoken to as the daemon does it."""
import json
import os
import runpy
import subprocess
import threading
import time

from .client import PATIENCE, Client

given = runpy.run_path("/bed/guest/codex/assemble.py")
SOURCE, LOADER = given["SOURCE"], given["LOADER"]
MAX_LINE = 1024 * 1024
PLACEHOLDERS = (".agents", ".aws", ".codex", ".git")


class Relayed(Client):
    """One relay. Its own lines are in `own`, the official messages where every client has them."""

    def __init__(self, name, record, folder, role="chat", images=None):
        super().__init__(name, record)
        self.own = []
        self.longest = 0
        self.count_of_lines = 0
        self.began = time.monotonic()
        self.program = subprocess.Popen(
            ["python3", "-I", "-c", LOADER], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.put(json.dumps(SOURCE))
        init = {"type": "init", "role": role, "cwd": folder, "version": "0"}
        self.send({**init, "images": images} if images else init)
        threading.Thread(target=self.read, daemon=True).start()

    def put(self, line):
        self.program.stdin.write(line.encode() + b"\n")
        self.program.stdin.flush()

    def write(self, message):
        self.put(json.dumps(message))

    def read(self):
        for line in self.program.stdout:
            self.longest = max(self.longest, len(line) - 1)
            self.count_of_lines += 1
            message = json.loads(line)
            if "type" in message:
                self.record(self.name, "server", message)
                with self.changed:
                    self.own.append(message)
                    self.changed.notify_all()
            else:
                self.heard(message)
        self.closed()

    def told(self, kind, since=0):
        """The first line of ours of this type, or None when none came in time."""
        def find():
            return next((message for message in self.own[since:] if message["type"] == kind), None)
        return self.wait(find)

    def errors(self):
        """What it said on stderr."""
        return "" if self.program.stderr.closed else self.program.stderr.read().decode()

    def end(self):
        """Closes its input, as the daemon does; answers (how it ended, what it said on stderr)."""
        if not self.program.stdin.closed:
            self.program.stdin.close()
        try:
            code = self.program.wait(PATIENCE)
        except subprocess.TimeoutExpired:
            self.program.kill()
            code = "had to be killed"
        with self.changed:
            self.changed.wait_for(lambda: self.gone, 5)
        return code, self.errors()


def relay(s, name, folder, **options):
    """A relay of the scene's, joined to the app-server on the usual socket."""
    client = Relayed(name, s.record, folder, **options)
    s.clients.append(client)
    return client


def stop(client, thread, turn, since):
    """The stop button: the turn, what it left running, then the empty folders. Gives the turn's end."""
    client.ask("turn/interrupt", {"threadId": thread, "turnId": turn})
    ended = client.until("turn/completed", since, where=lambda params: params["turn"]["id"] == turn)
    for terminal in client.result("thread/backgroundTerminals/list", {"threadId": thread})["data"]:
        client.ask("thread/backgroundTerminals/terminate", {"threadId": thread, "processId": terminal["processId"]})
    client.send({"type": "tidy"})
    return ended and ended["params"]["turn"]["status"]


def running(words):
    lines = subprocess.run(["ps", "-eo", "args"], capture_output=True, text=True).stdout.split("\n")
    return sum(line.strip() == words for line in lines)


def placeholders(folder):
    return [name for name in PLACEHOLDERS if os.path.lexists(os.path.join(folder, name))]


def project(name, is_repository=False):
    folder = os.path.join(os.getcwd(), name)
    os.makedirs(folder)
    if is_repository:
        subprocess.run(["git", "init", "-q", folder], check=True)
    return folder
