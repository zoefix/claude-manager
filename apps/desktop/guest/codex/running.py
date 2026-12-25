"""The relay run as the daemon runs it, in a folder and a home made for one test, for the tests that
look at what it says and at what it leaves behind. Loaded by them after assemble.py and
fake_server.py, which it uses."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest


def quicker(source, name, value):
    """The program with one of its waits shortened, or another of its limits changed."""
    lines = source.split("\n")
    found = [index for index, line in enumerate(lines) if line.startswith(f"{name} = ")]
    assert len(found) == 1, name
    lines[found[0]] = f"{name} = {value}"
    return "\n".join(lines)


def altered(source, old, new):
    assert source.count(old) == 1, old
    return source.replace(old, new)


class Running:
    """A relay as the daemon runs it, and what it wrote so far."""

    def __init__(self, folder, home, source=SOURCE, is_read=True, **init):
        environment = {**os.environ, "CODEX_HOME": os.path.join(folder, "elsewhere"), "HOME": home}
        self.process = subprocess.Popen(
            [sys.executable, "-I", "-c", LOADER],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=environment,
        )
        self.lines = []
        self.changed = threading.Condition()
        self.is_over = False
        self.write_raw(json.dumps(source).encode())
        self.write({"type": "init", "role": "chat", "cwd": folder, "version": "0.1.71", **init})
        if is_read:
            self.start_reading()

    def start_reading(self):
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            with self.changed:
                self.lines.append(line)
                self.changed.notify_all()
        with self.changed:
            self.is_over = True
            self.changed.notify_all()

    def write_raw(self, data):
        self.process.stdin.write(data + b"\n")
        self.process.stdin.flush()

    def write(self, message):
        self.write_raw(json.dumps(message).encode())

    def wait(self, is_it, timeout=20):
        """The first line that `is_it`, as a message."""

        def look():
            found.extend(message for message in map(json.loads, self.lines) if is_it(message))
            return found or self.is_over

        found = []
        with self.changed:
            self.changed.wait_for(look, timeout)
        if not found:
            raise AssertionError(f"not among {[line[:200] for line in self.lines]}")
        return found[0]

    def wait_type(self, kind):
        return self.wait(lambda message: message.get("type") == kind)

    def end(self, timeout=20):
        """(its exit code, what it printed on stderr) once it ended by itself."""
        code = self.process.wait(timeout)
        with self.changed:
            self.changed.wait_for(lambda: self.is_over, timeout)
        return code, self.process.stderr.read()

    def close(self):
        self.process.kill()
        self.process.wait()
        for pipe in (self.process.stdin, self.process.stdout, self.process.stderr):
            try:
                pipe.close()
            except OSError:
                pass


class RelayTest(unittest.TestCase):
    def setUp(self):
        # Short: a socket's path has to fit in some 100 bytes.
        self.folder = os.path.realpath(tempfile.mkdtemp(dir="/tmp"))
        self.addCleanup(shutil.rmtree, self.folder)
        self.home = os.path.join(self.folder, "h")

    def serve(self):
        server = FakeServer(os.path.join(self.home, ".codex"))
        self.addCleanup(server.close)
        return server

    def run_relay(self, source=SOURCE, **options):
        relay = Running(self.folder, self.home, source, **options)
        self.addCleanup(relay.close)
        return relay

    def joined(self, **options):
        server = self.serve()
        relay = self.run_relay(**options)
        server.greet()
        self.assertEqual(json.loads(server.read()), {"method": "initialized"})
        relay.wait_type("ready")
        return server, relay

    def until(self, is_so, timeout=10):
        deadline = time.monotonic() + timeout
        while not is_so() and time.monotonic() < deadline:
            time.sleep(0.02)
        return is_so()

    def dotted(self, folder=None):
        return sorted(name for name in os.listdir(folder or self.folder) if name.startswith("."))
