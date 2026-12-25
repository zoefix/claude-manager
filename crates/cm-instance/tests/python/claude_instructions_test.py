"""Tests the helper for CLAUDE.md and AGENTS.md against a temporary home folder.

Run: python3 -I claude_instructions_test.py <folder holding instructions.py>
"""

import hashlib
import io
import json
import os
import stat
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, sys.argv.pop(1))
import instructions  # noqa: E402


def revision(data):
    return hashlib.sha256(data).hexdigest()


def request(data, expected=None):
    return io.BytesIO(json.dumps({"expected": expected}).encode() + b"\n" + data)


def answer(output):
    header, _, body = output.getvalue().partition(b"\n")
    return json.loads(header), body


class Home(unittest.TestCase):
    whose = "claude"
    parts = (".claude", "CLAUDE.md")

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.home = self.temporary.name
        self.folder = os.path.join(self.home, self.parts[0])
        self.file = os.path.join(self.folder, self.parts[1])

    def tearDown(self):
        self.temporary.cleanup()

    def read(self):
        output = io.BytesIO()
        instructions.read(output, self.home, instructions.FILES[self.whose])
        return answer(output)

    def write(self, data, expected=None):
        output = io.BytesIO()
        self.write_from(request(data, expected), output)
        return answer(output)[0]

    def write_from(self, source, output):
        instructions.write(source, output, self.home, instructions.FILES[self.whose])

    def refusal(self, operation):
        with self.assertRaises(instructions.Refused) as caught:
            operation()
        return caught.exception.reason

    def leftovers(self):
        return [name for name in os.listdir(self.folder) if name != self.parts[1]]


class ReadTests(Home):
    def test_reports_missing_without_creating_anything(self):
        self.assertEqual(self.read(), ({"state": "missing", "home": self.home}, b""))
        self.assertFalse(os.path.exists(self.folder))
        os.mkdir(self.folder)
        self.assertEqual(self.read()[0]["state"], "missing")

    def test_returns_the_exact_bytes(self):
        os.mkdir(self.folder)
        data = "# 規則\r\n- 使用繁體中文\n".encode()
        with open(self.file, "wb") as target:
            target.write(data)
        self.assertEqual(self.read(), ({"state": "present", "home": self.home}, data))

    def test_refuses_links_special_files_and_oversized_files(self):
        os.mkdir(self.folder)
        outside = os.path.join(self.home, "outside.md")
        with open(outside, "w") as target:
            target.write("secret")
        os.symlink(outside, self.file)
        self.assertEqual(self.refusal(self.read), "link")
        os.unlink(self.file)

        os.mkfifo(self.file)
        self.assertEqual(self.refusal(self.read), "special")
        os.unlink(self.file)

        os.mkdir(self.file)
        self.assertEqual(self.refusal(self.read), "special")
        os.rmdir(self.file)

        with open(self.file, "wb") as target:
            target.write(b"a" * (instructions.MAX_BYTES + 1))
        self.assertEqual(self.refusal(self.read), "size")

    def test_refuses_a_linked_folder(self):
        elsewhere = os.path.join(self.home, "elsewhere")
        os.mkdir(elsewhere)
        os.symlink(elsewhere, self.folder)
        self.assertEqual(self.refusal(self.read), "folder")


class WriteTests(Home):
    def test_creates_the_folder_and_file_for_the_user(self):
        self.assertEqual(self.write(b"hello\n"), {"state": "saved", "home": self.home})
        folder = os.stat(self.folder)
        saved = os.stat(self.file)
        self.assertEqual(stat.S_IMODE(folder.st_mode), 0o700 & ~current_umask())
        self.assertEqual(stat.S_IMODE(saved.st_mode), 0o644)
        self.assertEqual((folder.st_uid, saved.st_uid), (os.getuid(), os.getuid()))
        self.assertEqual(self.read()[1], b"hello\n")
        self.assertEqual(self.leftovers(), [])

    def test_replaces_only_the_revision_it_was_given(self):
        self.write(b"first")
        self.assertEqual(self.write(b"second", revision(b"stale"))["state"], "changed")
        self.assertEqual(self.write(b"second", None)["state"], "changed")
        self.assertEqual(self.read()[1], b"first")
        self.assertEqual(self.write(b"second", revision(b"first"))["state"], "saved")
        self.assertEqual(self.read()[1], b"second")
        os.unlink(self.file)
        self.assertEqual(self.write(b"third", revision(b"second"))["state"], "changed")
        self.assertFalse(os.path.exists(self.file))

    def test_keeps_permissions_and_leaves_identical_content_alone(self):
        self.write(b"same")
        os.chmod(self.file, 0o600)
        before = os.stat(self.file)
        self.assertEqual(self.write(b"same", revision(b"same"))["state"], "saved")
        self.assertEqual(os.stat(self.file).st_ino, before.st_ino)
        self.write(b"changed", revision(b"same"))
        after = os.stat(self.file)
        self.assertNotEqual(after.st_ino, before.st_ino)
        self.assertEqual(stat.S_IMODE(after.st_mode), 0o600)

    def test_never_writes_through_a_link(self):
        os.mkdir(self.folder)
        outside = os.path.join(self.home, "outside.md")
        with open(outside, "wb") as target:
            target.write(b"outside")
        os.symlink(outside, self.file)
        self.assertEqual(self.refusal(lambda: self.write(b"x", revision(b"outside"))), "link")
        self.assertTrue(os.path.islink(self.file))
        with open(outside, "rb") as source:
            self.assertEqual(source.read(), b"outside")

        os.unlink(self.file)
        os.rmdir(self.folder)
        elsewhere = os.path.join(self.home, "elsewhere")
        os.mkdir(elsewhere)
        os.symlink(elsewhere, self.folder)
        self.assertEqual(self.refusal(lambda: self.write(b"x")), "folder")
        self.assertEqual(os.listdir(elsewhere), [])

    def test_refuses_a_folder_owned_by_someone_else(self):
        os.mkdir(self.folder)
        with mock.patch.object(instructions.os, "getuid", return_value=os.getuid() + 1):
            self.assertEqual(self.refusal(lambda: self.write(b"x")), "owner")
        self.assertFalse(os.path.exists(self.file))

    def test_refuses_oversized_content_and_bad_requests(self):
        limit = instructions.MAX_BYTES
        self.assertEqual(self.write(b"a" * limit)["state"], "saved")
        too_big = b"b" * (limit + 1)
        self.assertEqual(self.refusal(lambda: self.write(too_big, revision(b"a" * limit))), "size")
        for data, expected in [
            (b"x", "A" * 64),
            (b"x", "a" * 63),
            (b"x", 7),
            (b"nul\0", revision(b"a" * limit)),
            (b"\xff\xfe", revision(b"a" * limit)),
        ]:
            with self.assertRaises(ValueError):
                self.write(data, expected)
        with self.assertRaises(ValueError):
            self.write_from(io.BytesIO(b'{"expected":null,"extra":1}\n'), io.BytesIO())
        with self.assertRaises(ValueError):
            self.write_from(io.BytesIO(b'{"expected":null}'), io.BytesIO())
        self.assertEqual(self.read()[1], b"a" * limit)

    def test_a_failed_write_keeps_the_old_file_and_no_temporary(self):
        self.write(b"old")
        with mock.patch.object(instructions.os, "fsync", side_effect=OSError("disk")):
            with self.assertRaises(OSError):
                self.write(b"new", revision(b"old"))
        self.assertEqual(self.read()[1], b"old")
        self.assertEqual(self.leftovers(), [])

    def test_main_answers_refusals_and_rejects_unknown_operations(self):
        os.mkdir(self.folder)
        os.symlink("/etc/hostname", self.file)
        output = io.BytesIO()
        with mock.patch.object(instructions.pwd, "getpwuid") as entry:
            entry.return_value.pw_dir = self.home
            instructions.main([self.whose, "read"], io.BytesIO(), output)
            self.assertEqual(
                answer(output)[0], {"state": "refused", "home": self.home, "reason": "link"}
            )
            for arguments in [
                [],
                ["delete"],
                ["read", "write"],
                [self.whose, "delete"],
                ["gemini", "read"],
            ]:
                with self.assertRaises(ValueError):
                    instructions.main(arguments, io.BytesIO(), io.BytesIO())


class CodexReadTests(ReadTests):
    whose = "codex"
    parts = (".codex", "AGENTS.md")


class CodexWriteTests(WriteTests):
    whose = "codex"
    parts = (".codex", "AGENTS.md")

    def test_the_two_files_know_nothing_of_each_other(self):
        self.write(b"for Codex")
        output = io.BytesIO()
        instructions.read(output, self.home, instructions.FILES["claude"])
        self.assertEqual(answer(output)[0]["state"], "missing")
        self.assertEqual(os.listdir(self.home), [".codex"])


def current_umask():
    mask = os.umask(0)
    os.umask(mask)
    return mask


if __name__ == "__main__":
    unittest.main()
