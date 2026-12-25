"""One scene: the fake model, the clients, a record of what was said, and what has to be so."""
import itertools
import json
import os
import subprocess
import sys
import threading
import time

from .client import Pipes, Socket, listens, until
from .model import Model, tools

HOME = os.environ["HOME"]
CODEX_HOME = os.environ["CODEX_HOME"]
WORK = os.getcwd()
OUT = os.environ.get("BED_OUT", "/out")
LONGEST = 6000

CONFIG = """model = "{model}"
model_provider = "mock"
{top}
[model_providers.mock]
name = "mock"
base_url = "http://127.0.0.1:{port}/v1"
wire_api = "responses"
request_max_retries = {request_retries}
stream_max_retries = {stream_retries}
{more}
"""


def short(value, limit=600):
    text = value if isinstance(value, str) else json.dumps(value, ensure_ascii=False)
    return text if len(text) <= limit else f"{text[:limit]}…(+{len(text) - limit})"


def trimmed(value):
    """Pictures and other very long values cut, so that a sample stays a small file."""
    if isinstance(value, str):
        return value if len(value) <= LONGEST else f"{value[:200]}…(+{len(value) - 200})"
    if isinstance(value, list):
        return [trimmed(v) for v in value]
    if isinstance(value, dict):
        return {k: trimmed(v) for k, v in value.items()}
    return value


def flow(notes):
    """Names of the events in order, repeats counted."""
    names = []
    for note in notes:
        params = note.get("params") or {}
        item = params.get("item") or {}
        name = note["method"] + (f"[{item.get('type')}]" if item else "") + ("?" if "id" in note else "")
        if names and names[-1][0] == name:
            names[-1][1] += 1
        else:
            names.append([name, 1])
    return " → ".join(name if count == 1 else f"{name}×{count}" for name, count in names)


class Scene:
    def __init__(self, name, model="gpt-5.5", top="", more="", request_retries=0, stream_retries=0):
        self.name = name
        self.began = time.monotonic()
        self.lock = threading.Lock()
        self.sample = open(f"{OUT}/{name}.jsonl", "w", buffering=1, encoding="utf-8")
        self.log = open(f"{OUT}/{name}.stderr.log", "ab")
        self.model = Model()
        self.clients = []
        self.programs = []
        self.failed = []
        self.settings = dict(model=model, request_retries=request_retries, stream_retries=stream_retries)
        self.configure(top, more)

    def configure(self, top="", more=""):
        os.makedirs(CODEX_HOME, exist_ok=True)
        with open(f"{CODEX_HOME}/config.toml", "w", encoding="utf-8") as file:
            file.write(CONFIG.format(port=self.model.port, top=top, more=more, **self.settings))

    def record(self, client, side, message):
        ms = round((time.monotonic() - self.began) * 1000)
        line = {"ms": ms, "client": client, "from": side, "message": trimmed(message)}
        with self.lock:
            if not self.sample.closed:
                self.sample.write(json.dumps(line, ensure_ascii=False) + "\n")

    def step(self, words):
        print(f"\n## {words}", flush=True)

    def show(self, title, value, limit=600):
        print(f"{title}: {short(value, limit)}", flush=True)

    def check(self, words, fine):
        """A fact the app relies on, in words; one that is not so makes the scene fail."""
        print(f"{'ok  ' if fine else 'WRONG'} {words}", flush=True)
        if not fine:
            self.failed.append(words)

    def same(self, words, now, wanted):
        """`check` of a value, which tells what it is instead."""
        fine = now == wanted
        self.check(words if fine else f"{words}: {short(now)} and not {short(wanted)}", fine)

    def becomes(self, words, find, wanted):
        """`same`, with some time: the news come before it can be read."""
        until(lambda: find() == wanted)
        self.same(words, find(), wanted)

    def app(self, name="a", hello=True, args=(), env=None, **capabilities):
        client = Pipes(name, self.record, args=args, env=env, log=self.log)
        self.clients.append(client)
        if hello:
            client.hello(**capabilities)
        return client

    def server(self, path=None, args=(), env=None):
        """An app-server on a socket that several clients can share, once it listens or has given up: our relay waits
        for it only as long as an account's Linux needs."""
        where = path or f"{CODEX_HOME}/app-server-control/app-server-control.sock"
        listen = f"unix://{path}" if path else "unix://"
        program = subprocess.Popen(
            ["codex", *args, "app-server", "--listen", listen], stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL, stderr=self.log, env={**os.environ, **(env or {})})
        self.programs.append(program)
        until(lambda: listens(where) or program.poll() is not None)
        return program, where

    def join(self, name, path, hello=True, **capabilities):
        client = Socket(name, self.record, path)
        self.clients.append(client)
        if hello:
            client.hello(**capabilities)
        return client

    def thread(self, client, **params):
        """A new conversation with everything allowed, unless told otherwise."""
        fields = {"cwd": WORK, "approvalPolicy": "never", "approvalsReviewer": "user", "sandbox": "danger-full-access"}
        return client.result("thread/start", {**fields, **params})["thread"]["id"]

    def say(self, client, thread, words, wait=True, **params):
        """Starts a turn. Gives the notes from here on, and the turn's own end."""
        since = client.mark()
        given = words if isinstance(words, list) else [{"type": "text", "text": words}]
        answer = client.ask("turn/start", {"threadId": thread, "input": given, **params})
        if "error" in answer:
            self.show("turn/start refused", answer["error"])
            return since, None
        turn = answer["result"]["turn"]["id"]
        if not wait:
            return since, turn
        ended = client.until("turn/completed", since, where=lambda p: p["turn"]["id"] == turn)
        return since, ended and ended["params"]["turn"]

    def drive(self, client, thread, words, answers=(), **params):
        """A turn whose questions are answered in order; the last answer serves for all that follow.

        Gives (notes from here on, the questions, the turn's end). With no answers the first
        question is left open and the turn is not waited for any longer.
        """
        since, turn = self.say(client, thread, words, wait=False, **params)
        asked, left = [], list(answers)

        def ended():
            return next((n["params"]["turn"] for n in client.notes[since:]
                         if n["method"] == "turn/completed" and n["params"]["turn"]["id"] == turn), None)

        while turn and not ended() and (question := client.question_or(ended)):
            asked.append(question)
            if not left:
                break
            client.answer(question, left.pop(0) if len(left) > 1 else left[0])
        return since, asked, ended()

    def items(self, client, since, kind=None, method="item/completed"):
        found = [n["params"]["item"] for n in client.notes[since:] if n["method"] == method]
        return [i for i in found if kind is None or i["type"] == kind]

    def named(self, client, since, method):
        return [n["params"] for n in client.notes[since:] if n["method"] == method]

    def asked(self, at=-1):
        """A request the model got, without the long standing parts."""
        body = self.model.asked[at]
        return {k: v for k, v in body.items() if k not in ("instructions", "tools", "client_metadata")}

    def end(self):
        for client in self.clients:
            try:
                client.end()
            except (OSError, ValueError):
                pass
        for program in self.programs:
            program.terminate()
        with open(f"{OUT}/{self.name}.model.jsonl", "w", encoding="utf-8") as file:
            before = []
            for body in self.model.asked:
                kept = {k: v for k, v in body.items() if k not in ("instructions", "client_metadata")}
                same = sum(1 for _ in itertools.takewhile(lambda pair: pair[0] == pair[1], zip(before, body["input"])))
                before = body["input"]
                kept.update(tools=tools(body), input=trimmed(body["input"][same:]), input_as_before=same)
                file.write(json.dumps(kept, ensure_ascii=False) + "\n")
        self.sample.close()
        print(f"\n{self.name}: {'NOT ' if self.failed else ''}as the app relies on")
        sys.exit(1 if self.failed else 0)
