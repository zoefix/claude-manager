"""The real `codex` terminal screen, in a pseudo terminal, read as plain words."""
import fcntl
import os
import pty
import re
import signal
import struct
import termios
import threading
import time

from .client import PATIENCE, in_vain, until

# What a terminal answers when a program asks about cursor, abilities and colours.
REPLIES = (
    (b"\x1b[6n", b"\x1b[1;1R"), (b"\x1b[c", b"\x1b[?62;c"), (b"\x1b[?u", b"\x1b[?0u"),
    (b"\x1b]10;?", b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\"), (b"\x1b]11;?", b"\x1b]11;rgb:0000/0000/0000\x1b\\"))
CONTROL = re.compile(rb"\x1b(\][^\x07\x1b]*(\x07|\x1b\\)|\[[0-?]*[ -/]*[@-~]|[@-Z\\-_=>78])")


class Terminal:
    def __init__(self, *args, folder=None, rows=45, columns=140):
        self.raw = b""
        self.done = False
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ["TERM"] = "xterm-256color"
            os.chdir(folder or os.getcwd())
            os.execvp("codex", ["codex", *args])
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        while True:
            try:
                data = os.read(self.fd, 65536)
            except OSError:
                break
            if not data:
                break
            self.raw += data
            for question, reply in REPLIES:
                if question in data:
                    os.write(self.fd, reply)
        self.done = True

    def text(self, since=0):
        plain = CONTROL.sub(b" ", self.raw[since:]).decode("utf-8", "replace")
        return re.sub(r"\s+", " ", plain)

    def wait(self, words, since=0):
        return until(lambda: words in self.text(since))

    def press(self, keys):
        os.write(self.fd, keys if isinstance(keys, bytes) else keys.encode())

    def type(self, words):
        at = len(self.raw)

        def shown():
            """In that order, but not always in one piece: only what is new on the screen is drawn."""
            drawn = iter(self.text(at))
            return all(letter in drawn for letter in words)

        self.press(words)
        # Enter would be taken for a part of a pasted text, if it came along with the words.
        until(shown)
        time.sleep(0.5)
        self.press("\r")

    def choose(self, key):
        """Answers a question that fills the screen. Again when nothing else is drawn over it: a key that comes before
        the program is ready for it is lost."""
        for _ in range(10):
            at, end = len(self.raw), time.monotonic() + 3
            self.press(key)
            while time.monotonic() < end:
                if len(self.raw) > at + 200 or self.done:
                    return
                time.sleep(0.02)

    def settle(self, *words):
        """Past the questions of a first start (trust the folder, try a new model), up to these words; without any, to
        the prompt of a new conversation."""
        end = time.monotonic() + PATIENCE
        asked = set()
        while time.monotonic() < end and not self.done:
            seen = self.text()
            if "Use existing model" in seen and "model" not in asked:
                asked.add("model")
                self.choose("2")
            elif "Do you trust" in seen and "trust" not in asked:
                asked.add("trust")
                self.choose("\r")
            elif all(each in seen for each in words or ("To get started",)):
                time.sleep(0.5)
                return True
            time.sleep(0.1)
        if not self.done:
            in_vain(PATIENCE)
        return False

    def close(self, how=signal.SIGHUP):
        """Its window is gone, or with SIGKILL the program alone. Whether it ended."""
        os.kill(self.pid, how)
        return until(lambda: self.done)

    def leave(self):
        """Ctrl+C until it ends. Gives the last words it printed."""
        at = len(self.raw)

        def ended():
            if not self.done:
                self.press(b"\x03")
                time.sleep(0.5)
            return self.done

        until(ended)
        return self.text(at)
