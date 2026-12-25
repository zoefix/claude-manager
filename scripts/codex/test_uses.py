"""Offline tests: `python3 -I -m unittest discover -s scripts/codex -p 'test_*.py'`."""

from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import example  # noqa: E402
import uses  # noqa: E402

WIRE = "crates/cm-chat/src/codex/wire.rs"
SERVE = "crates/cm-instance/src/codex/codex-serve"


def found():
    with tempfile.TemporaryDirectory() as folder:
        example.write_app(Path(folder))
        return uses.sources(Path(folder), example.record()["methods"])


def gone(*way):
    """A change of the schema that takes something out."""
    def change(definitions):
        node = definitions["v2"]
        for part in way[:-1]:
            node = node[part]
        del node[way[-1]]

    return change


class Used(unittest.TestCase):
    def test_a_source_counts_by_its_name_or_by_a_method_it_names(self):
        self.assertEqual(sorted(found()), [
            WIRE, "crates/cm-daemon/src/team/quota.rs", SERVE, "crates/cm-instance/src/codex/settings.rs",
        ])

    def test_what_the_sources_have_a_word_for(self):
        used = uses.used(example.record(), found())
        self.assertEqual({name for group, name in used if group == "methods"}, {
            "thread/start", "account/logout", "item/tool/call", "turn/completed",
        })
        types = {name for group, name in used if group == "types"}
        self.assertLessEqual({
            "ThreadStartParams.cwd", "ThreadStartResponse.threadId", "ToolCallResponse.success",
            "TurnCompletedNotification.turn", "Turn.completedAt", "Turn.items", "Turn.status",
            "TurnStatus=completed", "TurnStatus=inProgress", "ThreadItem(agentMessage).text",
        }, types)
        # Only comments and tests, or files that have nothing to do with Codex, have these.
        for name in ("ThreadStartParams.personality", "ThreadItem(imageView).path", "Turn.usage", "TurnStatus=failed"):
            self.assertNotIn(name, types)
        self.assertEqual(used["types", "Turn.completedAt"], [WIRE])

    def test_settings_and_commands(self):
        used = uses.used(example.record(), found())
        self.assertEqual({key for key in used if key[0] == "settings"}, {
            ("settings", "config.mcp_servers"), ("settings", "Server.command"),
        })
        self.assertEqual(used["commands", "codex app-server --listen"], [SERVE])
        self.assertNotIn(("commands", "codex --cd"), used)


class Otherwise(unittest.TestCase):
    def otherwise(self, change):
        return uses.otherwise(example.record(), example.record("2.0.0", change), found())

    def test_what_the_app_does_not_use_may_go(self):
        self.assertEqual(self.otherwise(gone("Turn", "properties", "usage")), {})
        self.assertEqual(self.otherwise(gone("Usage")), {})

    def test_a_field_it_reads_is_missed(self):
        self.assertEqual(self.otherwise(gone("Turn", "properties", "completedAt")), {
            "Turn.completedAt": ("integer|null?", None, [WIRE]),
        })

    def test_a_field_that_holds_something_else_is_missed(self):
        def change(definitions):
            definitions["v2"]["Turn"]["properties"]["completedAt"] = example.text()

        self.assertEqual(self.otherwise(change)["Turn.completedAt"][:2], ("integer|null?", "string?"))

    def test_a_kind_a_value_and_a_method_are_missed(self):
        def change(definitions):
            del definitions["v2"]["ThreadItem"]["oneOf"][0]
            definitions["v2"]["TurnStatus"]["enum"].remove("inProgress")
            del definitions["ClientRequest"]["oneOf"][0]

        missed = self.otherwise(change)
        self.assertLessEqual({"ThreadItem(agentMessage).text", "TurnStatus=inProgress", "thread/start"}, set(missed))

    def test_what_it_would_have_to_say_and_does_not(self):
        def change(definitions):
            start = definitions["v2"]["ThreadStartParams"]
            start["properties"].update(trace=example.text(), hint=example.text())
            start["required"].append("trace")
            # What is only read may have more in it.
            definitions["v2"]["Turn"]["properties"]["trace"] = example.text()
            definitions["v2"]["Turn"]["required"].append("trace")

        self.assertEqual(self.otherwise(change), {"ThreadStartParams.trace": (None, "string", [])})


class Words(unittest.TestCase):
    def test_what_an_answer_may_be_known_by(self):
        """Not the name in it, which is another each time, nor single words or comments."""
        said = uses.sentences(found())
        self.assertEqual(said["no rollout found for "], [WIRE])
        self.assertFalse({"agentMessage", "id", "or so they say", "Never says "} & set(said))

    def test_python_and_shell(self):
        self.assertEqual(
            uses.words("# turn/started\nmethod = 'turn/completed'  # cwd\nfield = \"itemId\"\n", ".py"),
            {"method", "turn/completed", "field", "itemId"},
        )
        said = uses.words("#!/usr/bin/python3 -IS\nstatus = message['threadId']\n", "")
        self.assertLessEqual({"status", "message", "threadId"}, said)
        self.assertEqual(uses.words("# exec\n  exec | e) what=settings ;;\n", ""), {"exec", "e", "what", "settings"})

    def test_the_names_serde_makes(self):
        said = uses.words("struct A { turn_id: u8 }\nenum B { OnRequest }\n", ".rs")
        self.assertLessEqual({"turnId", "turn_id", "onRequest", "on-request", "on_request"}, said)

    def test_quotes_do_not_mislead(self):
        said = uses.words("let a = '\"'; let b = \"say \\\"turn\\\"\"; let c = \"cwd\"; // \"model\n", ".rs")
        self.assertIn("cwd", said)
        self.assertNotIn("model", said)


if __name__ == "__main__":
    unittest.main()
