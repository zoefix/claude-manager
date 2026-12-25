"""The relay's connection to the official app-server: WebSocket (RFC 6455) over its Unix socket.

Sent after notes.py, ahead of outbox.py, as one program. A message is one whole UTF-8 text, handed
on as the bytes it came in.
"""

import base64
import hashlib
import os
import socket
import struct
import time

WEBSOCKET_GUID = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
MAX_UPGRADE_LINE = 8 * 1024
MAX_UPGRADE_LINES = 100
UPGRADE_TIMEOUT_S = 10
# Far past anything the app-server sends: a longer one means the connection lost its place.
MAX_MESSAGE = 256 * 1024 * 1024
JOIN_WAIT_S = 10
JOIN_RETRY_S = 0.25
MORE_FRAME, TEXT_FRAME, BINARY_FRAME, CLOSE_FRAME, PING_FRAME, PONG_FRAME = 0, 1, 2, 8, 9, 10


class NoServer(Exception):
    """Nobody listens on the app-server's socket."""


class Refused(Exception):
    """Something listens there and would not have the relay; says what kind of no it was."""


def client_frame(kind, data):
    """One whole frame, masked as a client's has to be."""
    size = len(data)
    if size < 126:
        head = struct.pack(">BB", 0x80 | kind, 0x80 | size)
    elif size < 1 << 16:
        head = struct.pack(">BBH", 0x80 | kind, 0x80 | 126, size)
    else:
        head = struct.pack(">BBQ", 0x80 | kind, 0x80 | 127, size)
    mask = os.urandom(4)
    # As one large number: byte by byte, a long message would hold everything up.
    key = int.from_bytes((mask * (size // 4 + 1))[:size], "big")
    return head + mask + (int.from_bytes(data, "big") ^ key).to_bytes(size, "big")


class Link:
    """One connection. `on_ping` is given what the server's pings are to be answered with: this
    end never writes while it reads, or two full sockets could wait on each other for good."""

    def __init__(self, path):
        self.on_ping = None
        self.socket = socket.socket(socket.AF_UNIX)
        try:
            self.socket.settimeout(UPGRADE_TIMEOUT_S)
            self.socket.connect(path)
            self.file = self.socket.makefile("rb", 256 * 1024)
            self.upgrade()
            self.socket.settimeout(None)
        except BaseException:
            self.socket.close()
            raise

    def upgrade(self):
        key = base64.b64encode(os.urandom(16))
        self.socket.sendall(
            b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            b"Sec-WebSocket-Key: " + key + b"\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        status = self.file.readline(MAX_UPGRADE_LINE).split()
        if not status:
            raise ConnectionResetError("closed before it answered")
        if len(status) < 2 or not status[0].startswith(b"HTTP/"):
            raise Refused("not a WebSocket")
        if status[1] != b"101":
            raise Refused(f"HTTP {status[1][:3].decode('ascii', 'replace')}")
        accepted = None
        for _ in range(MAX_UPGRADE_LINES):
            name, _, value = self.file.readline(MAX_UPGRADE_LINE).strip().partition(b":")
            if not name:
                break
            if name.lower() == b"sec-websocket-accept":
                accepted = value.strip()
        if accepted != base64.b64encode(hashlib.sha1(key + WEBSOCKET_GUID).digest()):
            raise Refused("not a WebSocket")

    def take(self, size):
        data = self.file.read(size)
        if len(data) < size:
            raise ConnectionResetError("closed inside a frame")
        return data

    def read_frame(self):
        """(whether it is a message's last, its kind, what it holds)."""
        first, second = self.take(2)
        size = second & 0x7F
        if size == 126:
            size = struct.unpack(">H", self.take(2))[0]
        elif size == 127:
            size = struct.unpack(">Q", self.take(8))[0]
        # Only a client masks.
        if second & 0x80 or size > MAX_MESSAGE:
            raise ValueError("not a server's frame")
        return bool(first & 0x80), first & 0x0F, self.take(size)

    def read(self):
        """The next message; None once the server is gone."""
        pieces, size = [], 0
        try:
            while True:
                is_last, kind, data = self.read_frame()
                if kind == PING_FRAME:
                    if self.on_ping is not None:
                        self.on_ping(data)
                elif kind == CLOSE_FRAME:
                    return None
                elif kind in (MORE_FRAME, TEXT_FRAME, BINARY_FRAME):
                    pieces.append(data)
                    size += len(data)
                    if size > MAX_MESSAGE:
                        return None
                    if is_last:
                        return data if len(pieces) == 1 else b"".join(pieces)
        except (OSError, ValueError):
            return None

    def write(self, data):
        self.socket.sendall(data)

    def close(self):
        try:
            self.socket.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.socket.close()


def join_server(path):
    """A connection to the app-server, whoever started it. It may only just be starting, so this
    asks again until JOIN_WAIT_S are over."""
    deadline = time.monotonic() + JOIN_WAIT_S
    while True:
        try:
            return Link(path)
        except (FileNotFoundError, NotADirectoryError, ConnectionRefusedError):
            trouble = NoServer("nobody listens")
        except OSError as error:
            trouble = Refused(type(error).__name__)
        if time.monotonic() >= deadline:
            raise trouble
        time.sleep(JOIN_RETRY_S)
