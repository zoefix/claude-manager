"""A copy of a conversation goes by the settings of whoever takes it up, not by those of the original: the
servers and variables of its own. Of a part, and of all while a turn runs.

Relied on by crates/cm-daemon/src/chat/codex/ask.rs, crates/cm-daemon/src/mcp/codex/servers.rs
"""
from bed.events import call, message
from bed.scene import HOME, Scene

ASKS = {"approvalPolicy": "never", "approvalsReviewer": "user", "sandbox": "danger-full-access"}

s = Scene("copy_settings", model="gpt-5.5")
_, path = s.server()
a, b = s.join("a", path), s.join("b", path)


def given(name):
    return {"config": {
        f"mcp_servers.{name}": {"command": "python3", "args": ["-B", "/bed/bed/mcp_server.py"]},
        "shell_environment_policy.set": {"CM_TOOLS": name}}}


def names(client, thread):
    listed = client.result("mcpServerStatus/list", {"threadId": thread, "detail": "toolsAndAuthOnly"})["data"]
    return sorted(one["name"] for one in listed)


def copied(**params):
    """A copy that is let go at once."""
    asked = {"threadId": th, "excludeTurns": True, "approvalsReviewer": "user", **params}
    copy = a.result("thread/fork", asked)["thread"]["id"]
    a.result("thread/unsubscribe", {"threadId": copy})
    return copy


def take_up(copy, name):
    """By another client, with settings of its own."""
    b.result("thread/resume", {"threadId": copy, "excludeTurns": True, **ASKS, **given(name)})
    s.model.reply(call(f"c-{name}", "exec_command", {"cmd": f"echo [$CM_TOOLS] > {HOME}/{name}.txt"}))
    s.model.reply(message("done", f"m-{name}"))
    s.say(b, copy, "go on", approvalPolicy="never", sandboxPolicy={"type": "dangerFullAccess"})
    s.same("it has its own server, and not the original's", names(b, copy), [name])
    s.same("it has its own variable", open(f"{HOME}/{name}.txt").read().strip(), f"[{name}]")


th = s.thread(a, **given("first"))
turns = []
for words in ("one", "two"):
    s.model.reply(message(words, f"m-{words}"))
    since, _ = s.say(a, th, words)
    turns.append(a.until("turn/started", since)["params"]["turn"]["id"])
s.same("the original has its server", names(a, th), ["first"])

s.step("of a part")
take_up(copied(beforeTurnId=turns[1]), "part")

s.step("of all, while a turn runs")
s.model.reply(call("c-slow", "exec_command", {"cmd": "sleep 5", "yield_time_ms": 12000}))
s.model.reply(message("late", "m-late"))
since, _ = s.say(a, th, "wait", wait=False)
a.until("item/started", since, where=lambda params: params["item"]["type"] == "commandExecution")
copy = copied()
s.model.clear()
a.result("thread/name/set", {"threadId": copy, "name": "Another way"})
last = b.result("thread/turns/list", {"threadId": copy, "limit": 1, "itemsView": "full"})["data"][0]
s.same("the turn that runs is cut off in it", (last["status"], [item["type"] for item in last["items"]][:1]),
       ("interrupted", ["userMessage"]))
take_up(copy, "all")
s.end()
