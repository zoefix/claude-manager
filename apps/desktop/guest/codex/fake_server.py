"""An app-server's end of the relay's connection, for the tests: what it says is up to the test."""

import base64
import hashlib
import json
import os
import socket
import struct

GUID = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
ANSWER = {"userAgent": "claude_manager/0.180.0 (Debian 13; aarch64)", "codexHome": "/home/u/.codex"}


class FakeServer:
    def __init__(self, home):
        self.path = os.path.join(home, "app-server-control", "app-server-control.sock")
        os.makedirs(os.path.dirname(self.path), exist_ok=True)
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(self.path)
        self.listener.listen(4)
        self.listener.settimeout(20)
        self.connection = None

    def close(self):
        self.listener.close()
        self.hang_up()

    def hang_up(self):
        if self.connection is not None:
            self.connection.close()
            self.file.close()
            self.connection = None

    def accept(self, answer=None):
        """Takes a connection and answers its upgrade; with `answer` it says that instead."""
        self.connection, _ = self.listener.accept()
        self.connection.settimeout(20)
        self.file = self.connection.makefile("rb")
        key = None
        while (line := self.file.readline().strip()) != b"":
            name, _, value = line.partition(b":")
            if name.lower() == b"sec-websocket-key":
                key = value.strip()
        if answer is None:
            accepted = base64.b64encode(hashlib.sha1(key + GUID).digest())
            answer = (
                b"HTTP/1.1 101 Switching Protocols\r\nconnection: Upgrade\r\nupgrade: websocket\r\n"
                b"sec-websocket-accept: " + accepted + b"\r\n\r\n"
            )
        self.connection.sendall(answer)

    def read_frame(self):
        """(its kind, what it holds); the connection's end is an empty close."""
        head = self.file.read(2)
        if len(head) < 2:
            return 8, b""
        if not head[1] & 0x80:
            raise ValueError("a client's frame has to be masked")
        size = head[1] & 0x7F
        if size == 126:
            size = struct.unpack(">H", self.file.read(2))[0]
        elif size == 127:
            size = struct.unpack(">Q", self.file.read(8))[0]
        mask, data = self.file.read(4), self.file.read(size)
        return head[0] & 0x0F, bytes(byte ^ mask[index % 4] for index, byte in enumerate(data))

    def read(self):
        kind, data = self.read_frame()
        if kind != 1:
            raise ValueError(f"frame {kind} instead of a message")
        return data

    def write(self, data, kind=1, is_last=True):
        data = data if isinstance(data, bytes) else json.dumps(data).encode()
        first, size = (0x80 if is_last else 0) | kind, len(data)
        if size < 126:
            head = struct.pack(">BB", first, size)
        elif size < 1 << 16:
            head = struct.pack(">BBH", first, 126, size)
        else:
            head = struct.pack(">BBQ", first, 127, size)
        self.connection.sendall(head + data)

    def greet(self, answer=None):
        """The handshake up to `initialized`; answers what the client asked with."""
        self.accept()
        asked = json.loads(self.read())
        self.write({"id": asked["id"], "result": ANSWER} if answer is None else {"id": asked["id"], **answer})
        return asked
