"""Offline tests: `python3 -I -m unittest discover -s scripts/codex -p 'test_*.py'`."""

import contextlib
import datetime
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bump  # noqa: E402
import example  # noqa: E402
import official  # noqa: E402
import pin  # noqa: E402
import protocol  # noqa: E402
import scenes  # noqa: E402

NOTICE = "OpenAI Codex\nCopyright 2025 OpenAI\n"
NOTICES = f"""# Notices

### OpenAI Codex

- **What**: Codex 1.0.0.

{NOTICE}
### Something else

Version 1.0.0.
"""
DAY = datetime.datetime(2026, 12, 23, tzinfo=datetime.timezone.utc)
SENTENCE = "no rollout found for "


def loses_completed(definitions):
    del definitions["v2"]["Turn"]["properties"]["completedAt"]


def gets_cost(definitions):
    definitions["v2"]["Turn"]["properties"]["cost"] = {"type": "number"}


class Program:
    """Stands in for an official program: `silent` ones do not say what the app listens for."""

    silent = set()

    def __init__(self, place):
        self.place = place

    def says(self, sentences):
        return set() if self.place.name in self.silent else {SENTENCE} & set(sentences)


class Bump(unittest.TestCase):
    """The whole change on a small app, with a release from nowhere."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.repo = Path(folder.name)
        example.write_app(self.repo)
        source = pin.rewritten(bump.RELEASE.read_text(encoding="utf-8"), "1.0.0", [], "https://example.com", [], 1)
        self.places = {
            name: self.repo / name for name in ("RELEASE", "RECORD", "DECIDED", "NOTICES")
        }
        self.places["RELEASE"].write_text(source, encoding="utf-8")
        self.places["NOTICES"].write_text(NOTICES, encoding="utf-8")
        protocol.write(protocol.with_earlier(example.record(), []), self.places["RECORD"])
        self.changes = {}
        Program.silent = set()
        # The releases a scene goes wrong with, what was gone through beside which, and kept.
        self.wrong, self.gone_through, self.kept = set(), [], []
        for patched in (
            mock.patch.multiple(bump, REPO=self.repo, **self.places),
            mock.patch.object(bump, "fetched", lambda release, cache: (cache, 500_000_000)),
            mock.patch.object(bump, "recorded", lambda version, _: example.record(version, self.changes[version])),
            mock.patch.object(official, "look_up", lambda version: official.Release(version, DAY, [])),
            mock.patch.object(official, "notice", lambda version: NOTICE),
            mock.patch.object(official, "place_of", lambda version, cache: cache / version),
            mock.patch.object(official, "Program", Program),
            mock.patch.object(scenes, "rehearse", self.rehearse),
            mock.patch.object(scenes, "keep", self.kept.append),
        ):
            patched.start()
            self.addCleanup(patched.stop)

    def rehearse(self, package, folder, before):
        self.gone_through.append((package.name, before.name))
        return [scenes.Result("plan", 1, ["it plans"] if package.name in self.wrong else [], folder / "plan.txt")]

    def bump(self, version, change=lambda definitions: None, without=(), is_look=False):
        self.changes[version] = change
        with contextlib.redirect_stdout(io.StringIO()) as said:
            code = bump.bump(version, without, self.repo, is_look)
        return code, said.getvalue()

    def files(self):
        return {name: path.read_text(encoding="utf-8") for name, path in self.places.items() if path.exists()}

    def pinned(self):
        source = self.places["RELEASE"].read_text(encoding="utf-8")
        record = protocol.read(self.places["RECORD"])
        self.assertEqual(record["version"], pin.version(source))
        self.assertEqual(sorted(record["earlier"]), sorted(pin.earlier(source)))
        return pin.version(source), pin.earlier(source)

    def test_a_release_with_all_the_app_uses(self):
        code, said = self.bump("1.1.0", gets_cost)
        self.assertEqual(code, 0, said)
        self.assertIn("Turn.cost: not there -> number?", said)
        self.assertEqual(self.pinned(), ("1.1.0", ["1.0.0"]))
        notices = self.files()["NOTICES"]
        self.assertIn("Codex 1.1.0.", notices)
        self.assertIn("Version 1.0.0.", notices)
        # The release before the last one stays one that will do.
        self.gone_through.clear()
        self.assertEqual(self.bump("1.2.0", gets_cost)[0], 0)
        self.assertEqual(self.pinned(), ("1.2.0", ["1.0.0", "1.1.0"]))
        self.assertEqual(self.gone_through, [("1.2.0", "1.1.0"), ("1.0.0", "1.2.0"), ("1.1.0", "1.2.0")])
        self.assertEqual(len(self.kept), 2)

    def test_what_the_app_uses_is_gone(self):
        before = self.files()
        code, said = self.bump("1.1.0", loses_completed)
        self.assertEqual(code, 1)
        self.assertIn("Codex 1.1.0 does not have this as the app uses it:\n"
                      "  Turn.completedAt: integer|null? -> not there", said)
        self.assertIn("crates/cm-chat/src/codex/wire.rs", said)
        self.assertEqual(self.files(), before)
        self.places["DECIDED"].write_text(json.dumps({"1.1.0": {"Turn.completedAt": "startedAt will do"}}))
        self.assertEqual(self.bump("1.1.0", loses_completed)[0], 0)

    def test_an_earlier_release_lacks_what_the_app_came_to_use(self):
        self.assertEqual(self.bump("1.1.0", gets_cost)[0], 0)
        wire = self.repo / "crates/cm-chat/src/codex/wire.rs"
        wire.write_text(wire.read_text().replace("items:", "cost: f64,\n    items:"))
        before = self.files()
        code, said = self.bump("1.2.0", gets_cost)
        self.assertEqual(code, 1)
        self.assertIn("Accounts go on with Codex 1.0.0 until", said)
        self.assertIn("Turn.cost: number? -> not there", said)
        self.assertNotIn("Accounts go on with Codex 1.1.0", said)
        self.assertEqual(self.files(), before)
        # Somebody decides: its accounts have to wait for the download.
        self.assertEqual(self.bump("1.2.0", gets_cost, without=["1.0.0"])[0], 0)
        self.assertEqual(self.pinned(), ("1.2.0", ["1.1.0"]))

    def test_codex_says_something_in_other_words(self):
        before = self.files()
        Program.silent = {"1.1.0"}
        code, said = self.bump("1.1.0")
        self.assertEqual(code, 1)
        self.assertIn(f'"{SENTENCE}": said -> not there\n      crates/cm-chat/src/codex/wire.rs', said)
        self.assertEqual((self.files(), self.gone_through), (before, []))
        self.places["DECIDED"].write_text(json.dumps({"1.1.0": {f'"{SENTENCE}"': "it is told by its code"}}))
        self.assertEqual(self.bump("1.1.0")[0], 0)
        # The app listens for words that accounts with an earlier release never hear.
        Program.silent = {"1.0.0"}
        code, said = self.bump("1.2.0")
        self.assertEqual(code, 1)
        self.assertIn("Accounts go on with Codex 1.0.0 until", said)

    def test_a_scene_that_goes_wrong_with_any_of_them(self):
        before = self.files()
        for version in ("1.1.0", "1.0.0"):
            self.wrong = {version}
            code, said = self.bump("1.1.0")
            self.assertEqual(code, 1)
            self.assertIn("Nothing is written", said)
            self.assertEqual((self.files(), self.kept), (before, []))
        self.assertEqual(self.bump("1.1.0", without=["1.0.0"])[0], 0)

    def test_only_looking_writes_nothing(self):
        before = self.files()
        self.assertEqual(self.bump("1.1.0", gets_cost, is_look=True)[0], 0)
        self.assertEqual((self.files(), self.gone_through), (before, []))

    def test_the_same_release_again_keeps_the_earlier_ones(self):
        self.bump("1.1.0", gets_cost)
        before = self.files()
        self.assertEqual(self.bump("1.1.0", gets_cost)[0], 0)
        self.assertEqual(self.files()["RECORD"], before["RECORD"])
        self.assertEqual(self.pinned(), ("1.1.0", ["1.0.0"]))

    def test_another_notice_is_said(self):
        said = "The NOTICE of Codex 1.1.0 is not the one"
        with mock.patch.object(official, "notice", lambda version: NOTICE + "And somebody else\n"):
            self.assertIn(said, self.bump("1.1.0", is_look=True)[1])
        with mock.patch.object(official, "notice", lambda version: NOTICE.replace(" ", "\u00a0")):
            self.assertNotIn(said, self.bump("1.1.0", is_look=True)[1])

    def test_notices_without_codex_stop_it_before_anything_is_downloaded(self):
        self.places["NOTICES"].write_text("# Notices\n")
        with mock.patch.object(official, "look_up", side_effect=AssertionError):
            with self.assertRaisesRegex(SystemExit, "has 0 sections about Codex"):
                self.bump("1.1.0")


class Behind(unittest.TestCase):
    def behind(self, newest, published=lambda version, timeout: DAY):
        with mock.patch.object(official, "newest", newest), mock.patch.object(official, "published", published):
            with contextlib.redirect_stdout(io.StringIO()) as said:
                self.assertFalse(bump.behind())
        return said.getvalue()

    def test_it_only_says_how_long(self):
        version = pin.version(bump.RELEASE.read_text(encoding="utf-8"))
        later = DAY + datetime.timedelta(days=12, hours=3)
        said = self.behind(lambda timeout: official.Newest("9.9.9", later))
        self.assertIn(f"Codex {version} is 12 days older than the newest release, 9.9.9", said)
        self.assertIn("is the newest", self.behind(lambda timeout: official.Newest(version, DAY)))

    def test_without_a_network_it_says_that(self):
        def fails(timeout):
            raise OSError("no route")

        self.assertIn("no word from GitHub", self.behind(fails))


if __name__ == "__main__":
    unittest.main()
