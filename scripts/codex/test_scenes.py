"""Offline tests: `python3 -I -m unittest discover -s scripts/codex -p 'test_*.py'`.

Of the scenes only what can be seen without running them, which needs Linux and Codex itself."""

import contextlib
import io
import json
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import box  # noqa: E402
import samples  # noqa: E402
import scenes  # noqa: E402

# Addresses, accounts and folders that are not made up.
PRIVATE = re.compile(
    r"\b(?!127\.0\.0\.1\b|203\.0\.113\.)\d{1,3}(?:\.\d{1,3}){3}\b"
    r"|[\w.+-]+@(?!example\.com\b)[\w-]+\.\w+"
    r"|/(?:Users|home)/(?!me\b|lab\b)\w+"
)
# What the computer is called.
COMPUTER = re.compile(r'"remoteControl/status/changed".*?"serverName":"([^"]*)"')


class Written(unittest.TestCase):
    def test_each_says_what_it_looks_at_and_who_relies_on_it(self):
        for name in scenes.every():
            with self.subTest(name):
                looks, relies = scenes.about(name)
                self.assertRegex(looks, r"\w.*\.$")
                self.assertTrue(relies)
                self.assertEqual([path for path in relies if not (scenes.REPO / path).is_file()], [])

    def test_each_goes_by_its_own_name_and_checks_something(self):
        for name in scenes.every():
            with self.subTest(name):
                source = scenes.source(name)
                self.assertEqual(re.findall(r'^s = \w+\(\s*"(\w+)"', source, re.M), [name])
                self.assertRegex(source, r"\bs\.(check|same)\(")

    def test_every_sample_has_a_scene(self):
        recorded = {path.stem for path in (samples.ENGINE / "samples").glob("*.jsonl")}
        self.assertLessEqual(recorded | set(samples.RELAYED), set(scenes.every()))

    def test_nothing_in_them_and_in_the_samples_is_somebodys(self):
        for path in [*sorted(scenes.BED.rglob("*.py")), *samples.every()]:
            text = path.read_text(encoding="utf-8")
            self.assertEqual(PRIVATE.findall(text), [], path.name)
            self.assertLessEqual(set(COMPUTER.findall(text)), {box.NAME}, path.name)

    def test_the_box_has_a_name_of_its_own(self):
        line = box.words(Path("package"), Path("home"), "true")
        self.assertEqual(line[line.index("--hostname") + 1], box.NAME)


class Rehearse(unittest.TestCase):
    """The order of things, with scenes that say what they are told to."""

    def rehearse(self, goes):
        """`goes`: by scene, what each go at it gets wrong."""
        def play(name, package, before, folder):
            self.assertEqual(before, package)
            self.played.append(name)
            said = Path(self.folder.name, f"{folder.name}.txt")
            return scenes.Result(name, 1.0, goes[name].pop(0), said)

        self.played = []
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        with mock.patch.object(scenes, "play", play), mock.patch.object(scenes, "source", lambda name: "# alone\n"), \
                mock.patch.object(scenes, "about", lambda name: ("It looks.", ["crates/one.rs"])), \
                contextlib.redirect_stdout(io.StringIO()) as said:
            results = scenes.rehearse(Path("package"), Path(self.folder.name), sorted(goes))
        return results, said.getvalue()

    def test_one_that_goes_wrong_is_tried_once_more(self):
        results, said = self.rehearse({"a": [[]], "b": [["too slow"], []], "c": [["it plans"], ["it plans"]]})
        self.assertEqual(self.played, ["a", "b", "c", "b", "c"])
        self.assertEqual([(one.name, one.wrong) for one in results], [("a", []), ("b", []), ("c", ["it plans"])])
        self.assertIn("c: It looks.\n  no longer so: it plans\n  relied on by crates/one.rs\n", said)
        self.assertNotIn("too slow", said)
        self.assertNotIn("in time", said)
        self.assertIn("2 of 3 scenes go as the app relies on", said)

    def test_one_that_waited_in_vain_is_told_apart(self):
        said = "LATE  nothing in 90 s\\nWRONG it plans\\n"
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()) as told, \
                mock.patch.object(scenes.box, "words", lambda *_, **__: ["printf", said]):
            [result] = scenes.rehearse(Path("package"), Path(folder), ["plan"])
        self.assertEqual((result.wrong, result.late), (["it plans"], True))
        self.assertIn("  no longer so: it plans\n  Something did not come in time.", told.getvalue())


def entry(client, side, ms=1, **message):
    return {"ms": ms, "client": client, "from": side, "message": message}


ID = "01a2a6c0-b07e-7dd1-a9f0-be9ec9ff9ed3"
TURN = {"id": ID, "status": "completed", "items": [], "itemsView": "notLoaded", "error": None, "rootTurnId": ID}


class Samples(unittest.TestCase):
    def test_for_the_engine(self):
        text = samples.for_engine([
            entry("first", "client", id=1, method="turn/start", params={"threadId": "t"}),
            entry("first", "server", id=1, result={"turn": TURN}),
            entry("first", "server", method="remoteControl/status/changed", params={"serverName": "somebody"}),
            entry("first", "server", 9, method="turn/completed", params={"turn": TURN, "emittedAtMs": 5}),
        ])
        head, *rows = map(json.loads, text.splitlines())
        self.assertEqual(head, {"ids": [ID], "clients": {"a": "first"}})
        self.assertEqual(rows, [
            [1, "a>", "turn/start", {"threadId": "t"}, 1],
            [1, "a<", 1, {"result": {"turn": {"id": "#1", "status": "completed"}}}],
            [9, "a<", "turn/completed", {"turn": {"id": "#1", "status": "completed"}}],
        ])

    def test_for_the_daemon(self):
        """Only a relay's words, with its `ready` where the daemon waits for it, and few pieces."""
        made = samples.for_daemon([
            entry("direct", "client", id=1, method="initialize"),
            entry("talk", "client", type="init", role="chat"),
            entry("talk", "client", id=1, method="initialize"),
            entry("talk", "server", type="ready"),
            *[entry("talk", "server", method="item/agentMessage/delta", params={"itemId": "i"}) for _ in range(9)],
        ])
        self.assertEqual(list(made), ["talk"])
        said = [json.loads(line)["message"] for line in made["talk"].splitlines()]
        self.assertEqual([one.get("type") or one["method"] for one in said],
                         ["init", "ready", "initialize"] + ["item/agentMessage/delta"] * samples.PIECES)

    def test_what_a_release_says_in_another_form(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            recording = root / "plan.jsonl"
            with mock.patch.multiple(samples, ENGINE=root, DAEMON=root / "daemon", REPO=root):
                def record(**turn):
                    lines = [entry("a", "server", method="turn/completed", params={"turn": {**TURN, **turn}})]
                    recording.write_text("\n".join(map(json.dumps, lines)))

                for name in ("samples", "daemon"):
                    (root / name).mkdir()
                record()
                samples.keep("plan", recording)
                self.assertEqual(list((root / "samples").iterdir()), [], "nobody asked for a sample of it")
                (root / "samples/plan.jsonl").touch()
                self.assertEqual(samples.compare({"plan": recording}), ({}, {}))
                with contextlib.redirect_stdout(io.StringIO()):
                    samples.keep("plan", recording)
                other = "01a2a6c0-b07e-7dd1-a9f0-000000000000"
                record(id=other, rootTurnId=other)
                self.assertEqual(samples.compare({"plan": recording}), ({}, {}))
                for field, was, now, value in (
                    ("completedAt", "NoneType", "int", 7), ("status", "completed", "paused", "paused")):
                    record(**{field: value})
                    place = f"turn/completed.turn.{field}"
                    self.assertEqual(samples.compare({"plan": recording}),
                                     ({f"{place}: {was}": ["plan"]}, {f"{place}: {now}": ["plan"]}))
                said = samples.for_engine([json.loads(line) for line in recording.read_text().splitlines()])
                for other in ("samples/known.jsonl", "daemon/known.jsonl"):
                    (root / other).write_text(said)
                    self.assertEqual(samples.compare({"plan": recording})[1], {}, f"{other} has it")
                    (root / other).unlink()


if __name__ == "__main__":
    unittest.main()
