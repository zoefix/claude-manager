"""MCP servers: how each stands is told, who is asked before a tool runs and for how long a yes holds, and a reload.

Relied on by crates/cm-chat/src/codex/approval/tool.rs, crates/cm-chat/src/codex/rows/mcp.rs,
crates/cm-chat/src/codex/conversation/mcp.rs, crates/cm-chat/src/codex/usage/panel.rs,
crates/cm-daemon/src/mcp/codex/spelling.rs
"""
import json

from bed.events import call, message
from bed.mcp_server import DOT, TOOLS
from bed.scene import CODEX_HOME, Scene

SERVER = """
[mcp_servers.notes]
command = "python3"
args = ["-B", "/bed/bed/mcp_server.py"]
env = { MCP_EXTRA = "/home/lab/extra.json" }
"""
SETTINGS = f"{CODEX_HOME}/config.toml"
STARTUP = "mcpServer/startupStatus/updated"
s = Scene("mcp", model="gpt-5.5", more=SERVER)
a = s.app()


def stands(since, name):
    """What is told of a server since then."""
    return [p["status"] for p in s.named(a, since, STARTUP) if p["name"] == name]


def is_told(since, name, status):
    return a.until(STARTUP, since, where=lambda p: (p["name"], p["status"]) == (name, status))


def use(name, args, *answers, server="notes", **params):
    """The model calls one tool: what was asked about it, and its item."""
    s.model.reply(call("c-" + name, name, args, namespace=f"mcp__{server}"))
    s.model.reply(message("noted", "m-" + name))
    since, _ = s.say(a, th, f"use {name}", wait=False, **params)
    for answer in answers:
        question = a.question()
        if question:
            a.answer(question, answer)
    a.until("turn/completed", since)
    s.model.clear()
    items = s.items(a, since, "mcpToolCall")
    return s.named(a, since, "mcpServer/elicitation/request"), items[0] if items else {}


def came_to(item):
    """What the app shows of a call: how it went, what it gave back, or why it did not run."""
    result, error = item.get("result") or {}, item.get("error") or {}
    return item.get("status"), [part.get("text") for part in result.get("content", [])], error.get("message")


def yes(**more):
    return {"action": "accept", "content": {}, **({"_meta": more} if more else {})}


NO = {"action": "decline"}

# For the sample: before there is any conversation.
a.ask("mcpServerStatus/list", {"detail": "full"})

s.step("a server of the settings, and one given with the conversation")
since = a.mark()
th = s.thread(a, approvalPolicy="on-request", sandbox="workspace-write", config={
    "mcp_servers.second": {"command": "python3", "args": ["-B", "/bed/bed/mcp_server.py"]}})
for name in ("notes", "second"):
    is_told(since, name, "ready")
    s.same(f"{name}: it is told that it starts, and that it is ready", stands(since, name), ["starting", "ready"])
listed = a.result("mcpServerStatus/list", {"threadId": th, "detail": "toolsAndAuthOnly"})["data"]
s.same("asked for, both are connected, with their tools",
       {d["name"]: (d["runtimeStatus"], len(d["tools"])) for d in listed},
       {"notes": ("connected", len(TOOLS)), "second": ("connected", len(TOOLS))})

s.step("who is asked")
asked, item = use("look", {"name": "one"})
s.same("nobody about a tool that only reads", asked, [])
s.same("its item says whose it is, and what it was given", [item.get(key) for key in ("server", "tool", "arguments")],
       ["notes", "look", {"name": "one"}])
s.same("and what it gave back", came_to(item), ("completed", ["note one: hello"], None))
asked, item = use("save", {"name": "one", "text": "x"}, yes())
s.same("the person about one that does not say so, with what it is, what it is given, and how long a yes can hold",
       [(p["serverName"], {key: p["_meta"][key] for key in (
           "codex_approval_kind", "persist", "tool_name", "tool_description", "tool_params")}) for p in asked],
       [("notes", {"codex_approval_kind": "mcp_tool_call", "persist": ["session", "always"], "tool_name": "save",
                   "tool_description": "Saves one note.", "tool_params": {"name": "one", "text": "x"}})])
s.same("after a yes it runs", came_to(item)[0], "completed")
asked, _ = use("save", {"name": "two", "text": "y"}, yes(persist="session"))
s.same("a plain yes is for once: they are asked again", len(asked), 1)
asked, item = use("save", {"name": "three", "text": "z"})
s.same("a yes for this conversation holds", (asked, came_to(item)[0]), ([], "completed"))
_, item = use("wipe", {}, NO)
s.same("after a no it does not run, in words that the app knows",
       came_to(item), ("failed", [], "user rejected MCP tool call"))
_, item = use("wipe", {}, {"action": "cancel"})
s.same("so with a cancel", came_to(item), ("failed", [], "user cancelled MCP tool call"))
_, item = use("wipe", {}, yes(persist="always"))
with open(SETTINGS, encoding="utf-8") as file:
    kept = '[mcp_servers.notes.tools.wipe]\napproval_mode = "approve"\n' in file.read()
s.same("a yes for good is written into the person's settings, the way that the app writes it too",
       (came_to(item)[0], kept), ("completed", True))

s.step("what tools give back")
_, item = use("broken", {})
s.same("one that fails says why in what it gives back", came_to(item), ("failed", ["no such note"], None))
asked, _ = use("form", {}, {"action": "accept", "content": {"name": "kiwi", "keep": True}})
s.same("a question of the server's own comes the same way, but not as one about a tool",
       [(p["serverName"], p["mode"], (p["_meta"] or {}).get("codex_approval_kind")) for p in asked],
       [("notes", "form", None)])
# For the sample.
use("form", {}, NO)
use("slow", {})
_, item = use("picture", {})
s.same("a picture is in the item whole",
       (item.get("result") or {}).get("content"), [{"type": "image", "data": DOT, "mimeType": "image/png"}])
_, item = use("look", {"name": "two"}, server="second")
s.same("the server given with the conversation works like the other",
       came_to(item), ("completed", ["note two: hello"], None))
# For the sample: the app never asks for nobody without giving full access as well.
use("save", {"name": "four"}, server="second", approvalPolicy="never")
asked, item = use("save", {"name": "five"}, server="second", approvalPolicy="never",
                  sandboxPolicy={"type": "dangerFullAccess"})
s.same("with full access and nobody to be asked, every tool runs", (asked, came_to(item)[0]), ([], "completed"))

s.step("the settings change while the conversation is open")
with open(SETTINGS, "a", encoding="utf-8") as file:
    file.write('\n[mcp_servers.third]\ncommand = "python3"\nargs = ["-B", "/bed/bed/mcp_server.py"]\n')
# For the sample.
use("look", {"name": "x"}, server="third")
a.result("mcpServerStatus/list", {"threadId": th, "detail": "toolsAndAuthOnly"})
since = a.mark()
a.result("config/mcpServer/reload")
_, item = use("look", {"name": "x"}, server="third")
s.same("after a reload the conversation has the new server",
       (came_to(item)[0], stands(since, "third")), ("completed", ["starting", "ready"]))
_, item = use("look", {"name": "x"}, server="second")
s.same("and still the one that was given with it", came_to(item)[0], "completed")
# For the sample: a server that has another tool by now.
with open("/home/lab/extra.json", "w", encoding="utf-8") as file:
    json.dump([{"name": "added", "description": "New.", "annotations": {"readOnlyHint": True},
                "inputSchema": {"type": "object", "properties": {}}}], file)
use("added", {})

s.step("a server that does not start")
since = a.mark()
answer = a.ask("thread/start", {
    "cwd": "/home/lab/work", "config": {"mcp_servers.gone": {"command": "/no/such/program"}}})
s.check("the conversation opens all the same", "result" in answer)
told = is_told(since, "gone", "failed")
s.same("it is told that it failed", stands(since, "gone"), ["starting", "failed"])
s.check("and why", told and told["params"]["error"])
s.end()
