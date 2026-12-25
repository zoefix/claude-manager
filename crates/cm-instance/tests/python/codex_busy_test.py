"""Tests what tells whether something goes on in Codex's service, against a made-up service.

Run: python3 -I codex_busy_test.py <the program, as Linux gets it>
"""

import json
import os
import re
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import unittest

PROGRAM = sys.argv.pop(1)
TEXT, CLOSE, PING, PONG = 1, 8, 9, 10
UPGRADE = b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n"
IDLE = {"type": "idle"}
WORKING = {"type": "active", "activeFlags": []}


def frame(kind, data, is_last=True):
    size = len(data)
    if size < 126:
        length = bytes([size])
    elif size < 1 << 16:
        length = struct.pack(">BH", 126, size)
    else:
        length = struct.pack(">BQ", 127, size)
    return bytes([is_last << 7 | kind]) + length + data


def text(message):
    return frame(TEXT, json.dumps(message).encode())


def changed(thread, status):
    return text({"method": "thread/status/changed", "params": {"threadId": thread, "status": status}})


class Service(threading.Thread):
    """Codex's service for one client: `pages` are the open conversations, each with its state."""

    def __init__(self, path, *pages, commands=(), turns=(), ahead=(), instead=(), upgrade=UPGRADE, wrap=text):
        super().__init__(daemon=True)
        self.pages, self.commands = pages, commands
        # Of each conversation there is, the latest first: when it changed, and its turns, or None
        # when they cannot be read.
        self.turns = dict(turns)
        # What is sent ahead of the answers to a method, and instead of them; `None` hangs up.
        self.ahead, self.instead = dict(ahead), dict(instead)
        self.upgrade, self.wrap = upgrade, wrap
        self.heard, self.pongs = [], []
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(path)
        self.listener.listen()
        self.start()

    def run(self):
        with self.listener, self.listener.accept()[0] as client, client.makefile("rb") as self.file:
            while self.file.readline().strip():
                pass
            client.sendall(self.upgrade)
            while (message := self.hear()) is not None:
                method = message["method"]
                client.sendall(self.ahead.get(method, b""))
                if "id" not in message:
                    continue
                answer = self.instead[method] if method in self.instead else self.answer(method, message["params"])
                if answer is None:
                    return
                client.sendall(answer if isinstance(answer, bytes) else self.wrap({"id": message["id"], **answer}))

    def hear(self):
        while head := self.file.read(2):
            size = head[1] & 0x7F
            assert head[0] & 0x80 and head[1] & 0x80, "whole messages, masked"
            if size == 126:
                (size,) = struct.unpack(">H", self.file.read(2))
            mask = self.file.read(4)
            data = bytes(byte ^ mask[at % 4] for at, byte in enumerate(self.file.read(size)))
            if head[0] & 0x0F == TEXT:
                self.heard.append(json.loads(data))
                return self.heard[-1]
            self.pongs.append((head[0] & 0x0F, data))
        return None

    def answer(self, method, params):
        if method == "initialize":
            return {"result": {"userAgent": "claude_manager/0.180.0", "codexHome": "/home/zoe/.codex"}}
        if method == "config/mcpServer/reload":
            return {"result": {}}
        if method == "thread/loaded/list":
            at = int(params["cursor"] or 0)
            following = str(at + 1) if at + 1 < len(self.pages) else None
            return {"result": {"data": [*self.pages[at]] if self.pages else [], "nextCursor": following}}
        if method == "thread/list":
            rows = [{"id": thread, "updatedAt": changed} for thread, (changed, _) in self.turns.items()]
            return {"result": {"data": rows, "nextCursor": None}}
        thread = params["threadId"]
        if method == "thread/turns/list":
            if self.turns[thread][1] is None:
                return {"error": {"code": -32600, "message": f"no rollout found for thread id {thread}"}}
            rows = [{"id": "1", "status": status, "completedAt": at, "items": []} for status, at in self.turns[thread][1]]
            return {"result": {"data": rows, "nextCursor": None}}
        status = next(page[thread] for page in self.pages if thread in page)
        if method == "thread/read":
            return {"result": {"thread": {"id": thread, "status": status, "turns": []}}}
        if status == {"type": "notLoaded"}:
            return {"error": {"code": -32600, "message": f"thread not found: {thread}"}}
        running = [{"itemId": "call_1", "processId": "1", "command": "npm run dev"}]
        return {"result": {"data": running if thread in self.commands else [], "nextCursor": None}}

    def methods(self):
        return [message.get("method") for message in self.heard]


class CodexBusyTest(unittest.TestCase):
    def setUp(self):
        # The path of a socket has room for about a hundred characters.
        folder = tempfile.TemporaryDirectory(dir="/tmp")
        self.addCleanup(folder.cleanup)
        self.folder = folder.name

    def ask(self, program=PROGRAM, path=None, more=()):
        words = [sys.executable, "-IS", program, path or os.path.join(self.folder, "socket"), *more]
        return subprocess.run(words, capture_output=True, text=True, timeout=30)

    def assert_says(self, word, *pages, **manners):
        path = os.path.join(tempfile.mkdtemp(dir=self.folder), "s")
        service = Service(path, *pages, **manners)
        ended = self.ask(path=path)
        self.assertEqual((ended.returncode, ended.stdout, ended.stderr), (0, f"{word}\n", ""))
        service.join(10)
        return service

    def assert_cannot_tell(self, why, *pages, program=PROGRAM, **manners):
        path = os.path.join(tempfile.mkdtemp(dir=self.folder), "s")
        service = Service(path, *pages, **manners)
        self.assert_gave_up(why, self.ask(program, path))
        service.join(10)

    def assert_gave_up(self, why, ended):
        self.assertEqual((ended.returncode, ended.stdout), (1, ""))
        self.assertRegex(ended.stderr, rf"\Acannot tell whether Codex is busy: .*{why}.*\n\Z")

    def test_with_nothing_open_it_is_idle(self):
        service = self.assert_says("idle")
        self.assertEqual(service.methods(), ["initialize", "initialized", "thread/loaded/list"])

    def test_it_has_the_settings_read_again_and_asks_nothing(self):
        path = os.path.join(self.folder, "s")
        service = Service(path, {"this": WORKING})
        ended = self.ask(path=path, more=["reload"])
        self.assertEqual((ended.returncode, ended.stdout, ended.stderr), (0, "", ""))
        service.join(10)
        self.assertEqual(service.methods(), ["initialize", "initialized", "config/mcpServer/reload"])
        self.assertEqual(service.heard[-1]["params"], {})

    def test_it_tells_whether_a_turn_got_through_since(self):
        failed, running = ("failed", 120), ("inProgress", None)
        cases = (
            ("yes", {"this": (120, [("completed", 110)])}),
            ("yes", {"this": (101, [("completed", 101)])}),
            ("yes", {"this": (150, [running, failed, ("completed", 110)])}),
            ("yes", {"other": (150, []), "broken": (140, None), "this": (120, [("completed", 110)])}),
            ("no", {}),
            ("no", {"this": (99, [("completed", 99)])}),
            # Perhaps still with the release before, as the change came.
            ("no", {"this": (100, [("completed", 100)])}),
            # Only its name is another one since.
            ("no", {"this": (150, [("completed", 99)])}),
            ("no", {"this": (150, [running, failed, ("interrupted", 110)])}),
            ("no", {"broken": (140, None)}),
        )
        for answer, turns in cases:
            with self.subTest(turns=turns):
                path = os.path.join(tempfile.mkdtemp(dir=self.folder), "s")
                service = Service(path, turns=turns)
                ended = self.ask(path=path, more=["since", "100"])
                self.assertEqual((ended.returncode, ended.stdout, ended.stderr), (0, f"{answer}\n", ""))
                service.join(10)
                kinds = service.heard[2]["params"]["sourceKinds"]
                self.assertIn("appServer", kinds)
                self.assertFalse([kind for kind in kinds if kind.startswith("subAgent")])

    def test_one_that_cannot_list_its_conversations_tells_nothing(self):
        path = os.path.join(self.folder, "s")
        refused = {"error": {"code": -32603, "message": "it is broken"}}
        Service(path, instead={"thread/list": refused})
        self.assert_gave_up("thread/list: it is broken", self.ask(path=path, more=["since", "0"]))

    def test_it_says_who_it_is(self):
        with open(PROGRAM, encoding="utf-8") as program:
            version = re.search(r'^VERSION = "(.+)"$', program.read(), re.MULTILINE).group(1)
        hello, initialized = self.assert_says("idle").heard[:2]
        client = {"name": "claude_manager", "title": "Claude Manager", "version": version}
        self.assertEqual(hello["params"], {"clientInfo": client, "capabilities": {"experimentalApi": True}})
        self.assertEqual(initialized, {"method": "initialized"})

    def test_conversations_where_nothing_happens_are_idle(self):
        open_ones = {"over": IDLE, "failed": {"type": "systemError"}, "left": {"type": "notLoaded"}}
        service = self.assert_says("idle", open_ones)
        read, listed = "thread/read", "thread/backgroundTerminals/list"
        self.assertEqual(service.methods()[3:], [read, listed, read, listed, read])

    def test_a_turn_is_busy_whether_it_works_or_waits(self):
        waiting = {"type": "active", "activeFlags": ["waitingOnApproval"]}
        for status in (WORKING, waiting, {"type": "somethingNew"}):
            with self.subTest(status=status):
                self.assert_says("busy", {"over": IDLE, "this": status})

    def test_a_command_in_the_background_is_busy(self):
        self.assert_says("busy", {"over": IDLE, "this": IDLE}, commands=["this"])
        self.assert_says("busy", {"failed": {"type": "systemError"}}, commands=["failed"])

    def test_every_page_counts(self):
        self.assert_says("busy", {"first": IDLE}, {}, {"last": WORKING})
        service = self.assert_says("idle", {"first": IDLE}, {}, {"last": IDLE})
        lists = [message["params"] for message in service.heard if message["method"] == "thread/loaded/list"]
        self.assertEqual(lists, [{"cursor": None}, {"cursor": "1"}, {"cursor": "2"}])

    def test_a_turn_that_begins_meanwhile_is_busy(self):
        both = {"first": IDLE, "second": IDLE}
        begins = {"thread/backgroundTerminals/list": changed("first", WORKING)}
        self.assert_says("busy", both, ahead=begins)
        self.assert_says("idle", both, ahead={"thread/read": changed("first", IDLE)})

    def test_what_the_service_asks_is_left_to_others(self):
        # Its numbers are its own: one may be that of an answer still to come.
        method = "item/commandExecution/requestApproval"
        questions = b"".join(text({"id": number, "method": method, "params": {}}) for number in range(9))
        service = self.assert_says("idle", {"this": IDLE}, ahead={"thread/read": questions})
        self.assertEqual(len(service.heard), 5)
        self.assertTrue(all("method" in message for message in service.heard))

    def test_messages_come_in_any_form(self):
        def in_pieces(message):
            data = json.dumps(message).encode()
            pieces = frame(TEXT, data[:9], False), frame(PING, b"there?"), frame(0, data[9:20], False)
            return b"".join(pieces) + frame(0, data[20:])

        service = self.assert_says("idle", {"this": IDLE}, wrap=in_pieces)
        self.assertEqual(service.pongs, [(PONG, b"there?")] * 4)
        for size in (300, 200_000):
            with self.subTest(size=size):
                self.assert_says("busy", {"this": WORKING}, wrap=lambda message: text({**message, "more": "x" * size}))

    def test_an_error_is_no_answer(self):
        refused = {"error": {"code": -32603, "message": "it\nis broken"}}
        for method in ("initialize", "thread/loaded/list", "thread/read", "thread/backgroundTerminals/list"):
            with self.subTest(method=method):
                self.assert_cannot_tell(rf"{method}: it\\nis broken", {"this": IDLE}, instead={method: refused})

    def test_it_does_not_wait_for_ever(self):
        with open(PROGRAM, encoding="utf-8") as program:
            hasty, count = re.subn("^LIMIT_S = 10$", "LIMIT_S = 0.5", program.read(), flags=re.MULTILINE)
        self.assertEqual(count, 1)
        path = os.path.join(self.folder, "hasty")
        with open(path, "w", encoding="utf-8") as program:
            program.write(hasty)
        why = "no answer within 0.5 s"
        self.assert_cannot_tell(why, program=path, instead={"thread/loaded/list": b""})
        self.assert_cannot_tell(why, program=path, upgrade=b"")

    def test_nobody_listens(self):
        self.assert_gave_up("FileNotFoundError", self.ask())
        with socket.socket(socket.AF_UNIX) as left_behind:
            left_behind.bind(os.path.join(self.folder, "socket"))
        self.assert_gave_up("ConnectionRefusedError", self.ask())

    def test_somebody_else_listens(self):
        self.assert_cannot_tell("no WebSocket there", upgrade=b"HTTP/1.1 400 Bad Request\r\n\r\n")
        self.assert_cannot_tell("no WebSocket there", upgrade=b"\r\n")

    def test_the_service_ends_meanwhile(self):
        for last in (None, frame(CLOSE, b"\x03\xe8")):
            with self.subTest(last=last):
                self.assert_cannot_tell("the service hung up", {"this": IDLE}, instead={"thread/read": last})

    def test_answers_that_make_no_sense(self):
        endless = b"\x81\x7f" + struct.pack(">Q", 65 * 1024 * 1024)
        self.assert_cannot_tell("a message is too long", {"this": IDLE}, instead={"thread/read": endless})
        for answer in (frame(TEXT, b"<html>"), text([]), {}, {"result": {"thread": {}}}):
            with self.subTest(answer=answer):
                self.assert_cannot_tell("Error", {"this": IDLE}, instead={"thread/read": answer})


if __name__ == "__main__":
    unittest.main()
