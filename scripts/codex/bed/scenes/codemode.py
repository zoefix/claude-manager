"""The current models write small programs that call the tools: each call is asked about and shown by itself.

Relied on by crates/cm-chat/src/codex/rows/mod.rs, crates/cm-chat/src/codex/conversation/cards.rs,
crates/cm-chat/src/codex/conversation/rows.rs
"""
from bed.events import custom, message
from bed.scene import Scene

SERVER = '\n[mcp_servers.notes]\ncommand = "python3"\nargs = ["-B", "/bed/bed/mcp_server.py"]\n'
s = Scene("codemode", model="gpt-6.2-sol", more=SERVER)
a = s.app()
th = s.thread(a, approvalPolicy="untrusted", sandbox="danger-full-access")


def program(title, source, answers=({"decision": "accept"},)):
    """What a program came to: what was asked about which items, the items, and how its turn ended."""
    s.step(title)
    s.model.reply(custom("x1", "exec", source))
    s.model.reply(message("went on", "m"))
    since, asked, turn = s.drive(a, th, title, answers)
    s.model.clear()
    asked = [(q["method"], q["params"]["itemId"]) for q in asked]
    return asked, s.items(a, since), turn and turn["status"]


def of_kind(items, kind):
    return [item for item in items if item["type"] == kind]


asked, items, _ = program("two commands from one program", """
const [one, two] = await Promise.all([
  tools.exec_command({cmd: "echo first"}), tools.exec_command({cmd: "echo second"})]);
text(one.output + two.output);""")
commands = of_kind(items, "commandExecution")
s.same("each command is an item, with its own output",
       sorted((i["status"], i["exitCode"], i["aggregatedOutput"]) for i in commands),
       [("completed", 0, "first\n"), ("completed", 0, "second\n")])
s.same("each is asked about by its item", sorted(asked),
       sorted(("item/commandExecution/requestApproval", i["id"]) for i in commands))
s.check("no two have the same id", len({i["id"] for i in commands}) == 2)

asked, items, _ = program(
    "a file change",
    'text(await tools.apply_patch("*** Begin Patch\\n*** Add File: made.txt\\n+one\\n*** End Patch\\n"));')
changes = of_kind(items, "fileChange")
s.same("a change to files is an item too",
       [(i["status"], [(c["path"], c["kind"]["type"], c["diff"]) for c in i["changes"]]) for i in changes],
       [("completed", [("/home/lab/work/made.txt", "add", "one\n")])])
s.same("and is asked about by it", asked, [("item/fileChange/requestApproval", i["id"]) for i in changes])

_, items, _ = program("an MCP tool", 'text(await tools.mcp__notes__look({name: "one"}));',
                      [{"action": "accept", "content": {}}])
s.same("so is a tool of a server",
       [(i["server"], i["tool"], i["status"], i["arguments"]) for i in of_kind(items, "mcpToolCall")],
       [("notes", "look", "completed", {"name": "one"})])

_, _, status = program("a program that fails", 'throw new Error("no such thing");')
s.same("a program that fails does not end the turn", status, "completed")
# Only for the sample.
program("the names a program can call", "text(ALL_TOOLS.map(t => t.name).join(' '));")
s.end()
