"""Makes PNG files without any library."""
import base64
import os
import struct
import zlib


def png(width, height, noise=False, colour=(200, 60, 60)):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    if noise:
        rows = b"".join(b"\0" + os.urandom(width * 3) for _ in range(height))
    else:
        rows = (b"\0" + bytes(colour) * width) * height
    head = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b"")


def size(data):
    """Width and height out of a PNG's header, or None."""
    return struct.unpack(">II", data[16:24]) if data[:4] == b"\x89PNG" else None


def data_url(data, kind="image/png"):
    return f"data:{kind};base64,{base64.b64encode(data).decode()}"


def from_data_url(url):
    return base64.b64decode(url.split(",", 1)[1])
