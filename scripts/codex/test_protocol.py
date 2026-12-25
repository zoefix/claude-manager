"""Offline tests: `python3 -I -m unittest discover -s scripts/codex -p 'test_*.py'`."""

from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import example  # noqa: E402
import protocol  # noqa: E402


class Flat(unittest.TestCase):
    def test_every_method_says_who_speaks_and_what(self):
        self.assertEqual(example.record()["methods"], {
            "thread/start": "asked by us: ThreadStartParams -> ThreadStartResponse",
            # Its answer is not named after it.
            "account/logout": "asked by us: null -> LogoutAccountResponse",
            "thread/goal/set": "asked by us: ThreadGoalSetParams -> ThreadGoalSetResponse",
            "initialized": "told by us: null",
            "item/tool/call": "asked by Codex: ToolCallParams -> ToolCallResponse",
            "turn/completed": "told by Codex: TurnCompletedNotification",
        })

    def test_fields_kinds_and_values_have_names(self):
        types = example.record()["types"]
        self.assertEqual(types["Turn.items"], "[ThreadItem]")
        self.assertEqual(types["Turn.completedAt"], "integer|null?")
        self.assertEqual(types["TurnStatus=inProgress"], "value")
        self.assertEqual(types["ThreadItem(agentMessage).text"], "string")
        self.assertEqual(types["ToolCallResponse.success"], "boolean")
        self.assertFalse([name for name in types if name.startswith(("JSONRPC", "ClientRequest", "v2"))])

    def test_a_kind_can_be_the_name_of_its_only_field(self):
        def change(definitions):
            definitions["v2"]["Turn"]["properties"]["why"] = example.ref("Why")
            only = example.fields(["http"], http=example.fields([], status={"type": "integer"}))
            definitions["v2"]["Why"] = {"oneOf": [example.text(enum=["other"]), only]}

        types = example.record(change=change)["types"]
        self.assertEqual(types["Why=other"], "value")
        self.assertEqual(types["Why(http).http.status"], "integer?")

    def test_settings_commands_and_features(self):
        record = example.record()
        self.assertEqual(record["settings"]["config.mcp_servers"], "{Server}?")
        self.assertEqual(record["settings"]["Server.command"], "string?")
        self.assertFalse([name for name in record["settings"] if "quiet" in name])
        self.assertEqual(record["commands"], {
            "codex exec": "command", "codex app-server": "command", "codex help": "command",
            "codex --cd": "option <DIR>", "codex --no-daemon": "option",
            "codex app-server --listen": "option <URL>",
        })
        self.assertEqual(record["features"], {"quiet": "under development, off", "loud": "stable, on"})


class Compared(unittest.TestCase):
    def test_what_came_what_went_and_what_changed(self):
        def change(definitions):
            turn = definitions["v2"]["Turn"]
            del turn["properties"]["completedAt"]
            turn["properties"]["usage"] = example.text()
            turn["properties"]["cost"] = {"type": "number"}

        apart = protocol.differences(example.record(), example.record("2.0.0", change))
        self.assertEqual(apart, {
            ("types", "Turn.completedAt"): ("integer|null?", None),
            ("types", "Turn.cost"): (None, "number?"),
            ("types", "Turn.usage"): ("Usage?", "string?"),
        })

    def test_the_record_brings_earlier_releases_back_whole(self):
        def second(definitions):
            del definitions["v2"]["Usage"]["properties"]["total"]
            definitions["v2"]["Turn"]["properties"]["cost"] = {"type": "number"}

        def third(definitions):
            definitions["v2"]["TurnStatus"]["enum"].append("lost")

        one, two, three = example.record("1.0.0"), example.record("2.0.0", second), example.record("3.0.0", third)
        kept = protocol.with_earlier(two, [one])
        self.assertEqual(protocol.earlier(kept, "1.0.0"), one)
        kept = protocol.with_earlier(three, [two, protocol.earlier(kept, "1.0.0")])
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder, "protocol.json")
            protocol.write(kept, path)
            kept = protocol.read(path)
        self.assertEqual(protocol.earlier(kept, "1.0.0"), one)
        self.assertEqual(protocol.earlier(kept, "2.0.0"), two)
        self.assertEqual(kept["version"], "3.0.0")


if __name__ == "__main__":
    unittest.main()
