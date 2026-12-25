"""Through our relay: what the daemon asks about a conversation beside it: its MCP servers, a copy of it up to a turn,
its own variables.

Relied on by crates/cm-daemon/src/chat/codex/ask.rs, crates/cm-daemon/src/chat/codex/settings.rs
"""
from bed.events import call, message
from bed.scene import Scene
from bed.relay import project, relay

MORE = """
[shell_environment_policy]
set = { OWN = "kept", CM_TOOLS = "the account's" }

[mcp_servers.notes]
command = "python3"
args = ["-B", "/bed/bed/mcp_server.py"]

[mcp_servers.gone]
command = "/no/such/program"
"""
SETTINGS = {"config": {"shell_environment_policy.set": {"CM_TOOLS": "on"}}}
FREE = {"approvalPolicy": "never", "approvalsReviewer": "user", "sandbox": "danger-full-access"}

s = Scene("relay_asks", model="gpt-5.5", more=MORE)
s.server()
folder = project("asks")
a = relay(s, "a", folder)
th = a.result("thread/start", {"cwd": folder, **FREE, **SETTINGS})["thread"]["id"]


def turns(thread):
    return a.result("thread/turns/list", {"threadId": thread, "limit": 20, "itemsView": "full"})["data"]


def copy_before(turn_id):
    """A copy of the conversation that ends before a turn."""
    return a.result("thread/fork", {
        "threadId": th, "excludeTurns": True, "approvalsReviewer": "user", "beforeTurnId": turn_id})["thread"]


def listed():
    return [each["id"] for each in a.result("thread/list", {"limit": 50})["data"]]


s.step("the variables of its commands")
s.model.reply(call("c1", "exec_command", {"cmd": "echo $CM_TOOLS $OWN > env.txt"}))
s.model.reply(message("one", "m1"))
s.say(a, th, "first", clientUserMessageId="k1")
s.same("our variables go before the account's, which keeps its others", open(f"{folder}/env.txt").read(), "on kept\n")

s.step("its MCP servers")
a.until("mcpServer/startupStatus/updated", 0, where=lambda p: p.get("name") == "gone" and p.get("status") == "failed")
answer = a.result("mcpServerStatus/list", {"threadId": th, "detail": "toolsAndAuthOnly"})
s.same("each MCP server has how it stands and its tools; one that did not start says why, one that did who it is", {
    each["name"]: [each["runtimeStatus"], len(each["tools"]), bool(each["toolsError"]), bool(each["serverInfo"])]
    for each in answer["data"]}, {"gone": ["failed", 0, True, False], "notes": ["connected", 7, False, True]})
s.same("neither MCP server comes from a plugin or wants a sign-in, and these are all",
       [*((each["pluginId"], each["authStatus"]) for each in answer["data"]), answer["nextCursor"]],
       [(None, "unsupported"), (None, "unsupported"), None])

s.step("what was said in a turn, then a copy that ends before it")
s.model.reply(message("two", "m2"))
second = [{"type": "text", "text": "second"}, {"type": "text", "text": "line"}]
_, turn = s.say(a, th, second, clientUserMessageId="k2")
items = a.result("thread/items/list", {"threadId": th, "turnId": turn["id"], "limit": 5, "deferImages": True})
s.same("thread/items/list has the items of that turn alone, the message part by part",
       [(entry["turnId"], entry["item"]["type"], [part["text"] for part in entry["item"].get("content", [])])
        for entry in items["data"]],
       [(turn["id"], "userMessage", ["second", "line"]), (turn["id"], "agentMessage", [])])
copy = copy_before(turn["id"])
s.same("the copy says what was said first, and is no sub-agent's", [copy["preview"], copy["parentThreadId"]],
       ["first", None])
s.same("whoever made a copy can leave it",
       a.result("thread/unsubscribe", {"threadId": copy["id"]}), {"status": "unsubscribed"})
s.same("a copy that ends before the second turn has the first one alone",
       [turn["items"][0]["clientId"] for turn in turns(copy["id"])], ["k1"])

s.step("a copy that ends before everything")
empty = copy_before(turns(th)[-1]["id"])
s.same("a copy that ends before everything is known by its empty preview", empty["preview"], "")
a.result("thread/unsubscribe", {"threadId": empty["id"]})
s.same("no list ever has an empty copy", sorted(listed()), sorted([th, copy["id"]]))
s.check("an empty copy can be deleted all the same", "result" in a.ask("thread/delete", {"threadId": empty["id"]}))
s.same("the others stay when an empty copy is deleted", sorted(listed()), sorted([th, copy["id"]]))
s.end()
