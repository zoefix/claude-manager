"""Offline tests: `python3 -I -m unittest discover -s scripts/codex -p 'test_*.py'`.

That the app, as it is now, keeps to what every Codex release it goes with has."""

from pathlib import Path
import re
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bump  # noqa: E402
import pin  # noqa: E402
import protocol  # noqa: E402
import uses  # noqa: E402


class App(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        source = bump.RELEASE.read_text(encoding="utf-8")
        cls.version, cls.earlier = pin.version(source), pin.earlier(source)
        cls.record = protocol.read(bump.RECORD)
        cls.found = uses.sources(bump.REPO, cls.record["methods"])

    def test_the_record_and_the_notices_are_about_its_releases(self):
        again = f"run `scripts/codex/bump.py {self.version}`"
        self.assertEqual(self.record["version"], self.version, again)
        self.assertEqual(sorted(self.record["earlier"]), sorted(self.earlier), again)
        named = re.findall(r"rust-v([\w.-]+)", bump.section(bump.NOTICES.read_text(encoding="utf-8")))
        self.assertEqual(set(named), {self.version})

    def test_the_earlier_releases_have_what_it_uses(self):
        for version in self.earlier:
            theirs = protocol.earlier(self.record, version)
            self.assertEqual(
                bump.undecided(self.record, theirs, self.found, bump.decided()), {},
                f"accounts may still have Codex {version}: do without, or write in decided.json why it is fine",
            )

    def test_every_method_it_names_is_one(self):
        methods = self.record["methods"]
        firsts = {method.partition("/")[0] for method in methods if "/" in method}
        for path, words in self.found.items():
            if path.endswith((".rs", ".py")):
                named = {word for word in words if re.fullmatch(r"[a-z][A-Za-z]*(/[A-Za-z_]+)+", word)}
                told = {name for name in named if name.partition("/")[0] in firsts}
                self.assertEqual(told - set(methods), set(), path)

    def test_the_tests_would_notice(self):
        """What the app surely uses is seen as used, so that it would be missed."""
        used = {name for _, name in uses.used(self.record, self.found)}
        self.assertLessEqual({
            "thread/resume", "turn/steer", "thread/backgroundTerminals/list", "item/tool/requestUserInput",
            "Turn.completedAt", "TurnStatus=interrupted", "ThreadItem(agentMessage).text",
            "ThreadItem(commandExecution).aggregatedOutput", "CommandExecutionApprovalDecision=accept",
            "ConfigRequirements.allowRemoteControl", "RawMcpServerConfig.http_headers", "config.project_doc_max_bytes",
            "codex app-server --listen", "codex --no-daemon", "daemon_updates",
        }, used)

    def test_only_releases_it_goes_with_have_decisions(self):
        self.assertLessEqual(set(bump.decided()), {self.version, *self.earlier})


if __name__ == "__main__":
    unittest.main()
