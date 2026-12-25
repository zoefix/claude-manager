"""What the relay writes, to the app and to the app-server: each end by a thread of its own, and
no line for the app longer than its log keeps.

Sent after link.py, ahead of images.py, as one program.
"""

import collections
import json
import threading

# The longest line the app keeps (`chat_host/line_log.rs`), its newline left out.
MAX_LINE = 1024 * 1024
# What is left of a long text at first, in characters; a line still too long keeps less and less.
KEPT_HEAD = 128 * 1024
KEPT_TAIL = 64 * 1024
LEAST_KEPT_HEAD = 256
# Then of its long lists, in entries: a message with thousands of small ones.
KEPT_ENTRIES = (2000, 500, 100, 20, 4)
MAX_WAITING_BYTES = 64 * 1024 * 1024
MAX_BATCH_BYTES = 256 * 1024
TOO_LONG_CODE = -32000


class Outbox:
    """What waits to go out at one end, written in the order it came by a thread of its own, so
    that nobody who has something to say waits for the other side to read: the app-server drops a
    client that reads its messages slowly. Only one far behind holds up whoever fills it."""

    def __init__(self, write, shape, on_broken=lambda: None):
        self.write = write
        self.shape = shape
        self.on_broken = on_broken
        self.changed = threading.Condition()
        self.waiting = collections.deque()
        self.size = 0
        self.is_broken = False
        threading.Thread(target=self.run, daemon=True).start()

    def put(self, data, is_urgent=False):
        """`is_urgent`: for the thread that reads this end, which must not wait on its writing."""
        with self.changed:
            self.changed.wait_for(lambda: is_urgent or self.is_broken or self.size < MAX_WAITING_BYTES)
            if not self.is_broken:
                self.waiting.append(data)
                self.size += len(data)
                self.changed.notify_all()

    def drain(self, timeout):
        """Whether everything put so far went out within `timeout` seconds."""
        with self.changed:
            return self.changed.wait_for(lambda: self.is_broken or self.size == 0, timeout) and not self.is_broken

    def take(self):
        with self.changed:
            self.changed.wait_for(lambda: self.waiting)
            taken, size = [], 0
            while self.waiting and size < MAX_BATCH_BYTES:
                taken.append(self.waiting.popleft())
                size += len(taken[-1])
            return taken, size

    def run(self):
        while True:
            taken, size = self.take()
            try:
                self.write(b"".join(self.shape(data) for data in taken))
            except (OSError, ValueError):
                with self.changed:
                    self.is_broken = True
                    self.waiting.clear()
                    self.changed.notify_all()
                self.on_broken()
                return
            with self.changed:
                self.size -= size
                self.changed.notify_all()


def encode(message):
    """A message as JSON on one line. Half of a surrogate pair, which UTF-8 cannot carry, becomes
    a question mark rather than cost the line."""
    return json.dumps(message, ensure_ascii=False, separators=(",", ":")).encode("utf-8", "replace")


def shorter(value, path, head, tail, entries, cut):
    """`value` with every text of more than `head` + `tail` characters, and with `entries` every
    longer list, down to its start and its end. `cut` gets, for each, where what is left of it is (a
    JSON Pointer into the line as it goes out) and how much there was."""
    if isinstance(value, str):
        if len(value) <= head + tail:
            return value
        cut.append({"at": path, "total": len(value)})
        return value[:head] + value[-tail:]
    if isinstance(value, list):
        kept = value
        if entries is not None and len(value) > entries:
            cut.append({"at": path, "total": len(value)})
            # The start of a turn is what the person said; the rest is what came last.
            first = entries // 4
            kept = value[:first] + value[first - entries :]
        return [shorter(each, f"{path}/{index}", head, tail, entries, cut) for index, each in enumerate(kept)]
    if isinstance(value, dict):
        return {
            key: shorter(each, f"{path}/{key.replace('~', '~0').replace('/', '~1')}", head, tail, entries, cut)
            for key, each in value.items()
        }
    return value


def shortened(message, head, tail, entries=None):
    cut = []
    kept = shorter(message, "", head, tail, entries, cut)
    return encode({**kept, "_cut": cut})


def fit(data):
    """One message for the app as a line it keeps: as it came when it is no longer than MAX_LINE,
    else with its long texts, and at last its long lists, cut, and `_cut` telling which."""
    if len(data) <= MAX_LINE:
        # Between two tokens is the only place JSON has a bare newline.
        return data.replace(b"\n", b" ") if b"\n" in data else data
    try:
        message = json.loads(data)
        if not isinstance(message, dict):
            raise ValueError("not a message")
        head, tail = KEPT_HEAD, KEPT_TAIL
        while head >= LEAST_KEPT_HEAD:
            line = shortened(message, head, tail)
            if len(line) <= MAX_LINE:
                return line
            head, tail = head // 2, tail // 2
        for entries in KEPT_ENTRIES:
            line = shortened(message, LEAST_KEPT_HEAD, LEAST_KEPT_HEAD // 2, entries)
            if len(line) <= MAX_LINE:
                return line
        if "id" in message and "method" not in message and len(str(message["id"])) <= LEAST_KEPT_HEAD:
            # Whoever asked is waiting: too long an answer is still one.
            refusal = {"code": TOO_LONG_CODE, "message": "the answer is too long to pass on"}
            return encode({"id": message["id"], "error": refusal})
    except (ValueError, RecursionError):
        pass
    return encode({"type": "dropped", "bytes": len(data)})


def app_line(data):
    return fit(data) + b"\n"
