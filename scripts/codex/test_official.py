"""Offline tests: `python3 -I -m unittest discover -s scripts/codex -p 'test_*.py'`."""

import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
from pathlib import Path
import sys
import tarfile
import tempfile
import threading
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import official  # noqa: E402

VERSION = "1.2.3"


def package(machine="aarch64", version=VERSION, mode=0o755, **files):
    """A small package as OpenAI makes them, and its bytes."""
    description = {"version": version, "target": f"{machine}-unknown-linux-musl"}
    content = {"codex-package.json": json.dumps(description), "bin/codex": "x" * 5000, **files}
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode="w:gz") as tar:
        for name, text in content.items():
            info = tarfile.TarInfo(name)
            info.size, info.mode = len(text), mode if name == "bin/codex" else 0o644
            tar.addfile(info, io.BytesIO(text.encode()))
    data = data.getvalue()
    return official.Package(machine, "tar.gz", len(data), hashlib.sha256(data).hexdigest()), data


class Page(BaseHTTPRequestHandler):
    """Stands in for GitHub. `files` are served by path; the first answers of `fails` go wrong."""

    files = {}
    fails = 0

    def do_GET(self):
        data = self.files.get(self.path)
        if data is None:
            return self.send_error(404)
        if Page.fails:
            Page.fails -= 1
            return self.send_error(503)
        said = self.headers.get("Range")
        start, end = (int(part) for part in said[len("bytes="):].split("-")) if said else (0, len(data))
        self.send_response(206 if said else 200)
        part = data[start:end + 1]
        self.send_header("Content-Length", str(len(part)))
        self.end_headers()
        self.wfile.write(part)

    def log_message(self, *_):
        pass


class Served(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.cache = Path(folder.name)
        server = ThreadingHTTPServer(("127.0.0.1", 0), Page)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.address = f"http://127.0.0.1:{server.server_port}"
        Page.files, Page.fails = {}, 0
        for name, value in (
            ("RELEASES", f"{self.address}/releases"), ("DOWNLOADS", f"{self.address}/rust-v"), ("PIECE", 1000),
        ):
            patch = mock.patch.object(official, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        # Nobody waits between the tries.
        patch = mock.patch("time.sleep")
        patch.start()
        self.addCleanup(patch.stop)


class Download(Served):
    def test_it_comes_in_pieces_and_is_kept(self):
        wanted, data = package()
        Page.files, Page.fails = {"/one": data}, 3
        path = official.download(wanted, f"{self.address}/one", self.cache)
        self.assertEqual(path.read_bytes(), data)
        self.assertEqual([one.name for one in self.cache.iterdir()], [wanted.name])
        Page.files = {}
        self.assertEqual(official.download(wanted, f"{self.address}/one", self.cache), path)

    def test_another_file_than_the_page_describes_is_not_kept(self):
        wanted, data = package()
        Page.files = {"/one": data[:-1] + b"?"}
        with self.assertRaisesRegex(SystemExit, "SHA-256 differs"):
            official.download(wanted, f"{self.address}/one", self.cache)
        self.assertEqual(list(self.cache.iterdir()), [])

    def test_a_server_that_only_fails_ends_it(self):
        wanted, _ = package()
        with self.assertRaisesRegex(SystemExit, "does not come"):
            official.download(wanted, f"{self.address}/one", self.cache)


class LookUp(Served):
    def page(self, sums=None, **changed):
        packages = [
            official.Package(machine, kind, 10, hashlib.sha256(f"{machine}{kind}".encode()).hexdigest())
            for machine in official.MACHINES for kind in official.KINDS
        ]
        assets = [
            {"name": one.name, "size": one.bytes, "digest": f"sha256:{one.sha256}", **changed} for one in packages
        ]
        listed = "".join(f"{one.sha256}  {one.name}\n" for one in packages if one.kind == "tar.gz")
        data = {"tag_name": f"rust-v{VERSION}", "published_at": "2026-12-23T01:47:07Z", "assets": assets}
        Page.files = {
            f"/releases/tags/rust-v{VERSION}": json.dumps(data).encode(),
            f"/rust-v{VERSION}/codex-package_SHA256SUMS": (listed if sums is None else sums).encode(),
        }
        return packages

    def test_the_page_gives_the_packages(self):
        packages = self.page()
        release = official.look_up(VERSION)
        self.assertEqual((release.version, release.packages), (VERSION, packages))
        self.assertEqual(release.published.isoformat(), "2026-12-23T01:47:07+00:00")

    def test_both_places_have_to_agree(self):
        name = f"codex-package-aarch64-unknown-linux-musl.tar.gz"
        self.page(sums=f"{'0' * 64}  {name}\n")
        with self.assertRaisesRegex(SystemExit, "two checksums"):
            official.look_up(VERSION)
        self.page(sums="")
        with self.assertRaisesRegex(SystemExit, "none of its packages"):
            official.look_up(VERSION)
        self.page(digest=None)
        with self.assertRaisesRegex(SystemExit, "with a SHA-256"):
            official.look_up(VERSION)


class Check(unittest.TestCase):
    def check(self, *made):
        with tempfile.TemporaryDirectory() as folder:
            archives = []
            for at, (_, data) in enumerate(made):
                archives.append(Path(folder, f"{at}.tar.gz"))
                archives[-1].write_bytes(data)
            return official.check(VERSION, "aarch64", archives)

    def test_both_compressions_hold_the_same(self):
        size = self.check(package(), package())
        self.assertGreater(size, 5000)
        with self.assertRaisesRegex(SystemExit, "do not hold the same"):
            self.check(package(), package(**{"bin/more": "y"}))

    def test_what_the_scripts_expect_is_there(self):
        for made in (package(version="1.2.4"), package(machine="x86_64"), package(mode=0o644)):
            with self.assertRaisesRegex(SystemExit, "made in another way"):
                self.check(made)


if __name__ == "__main__":
    unittest.main()
