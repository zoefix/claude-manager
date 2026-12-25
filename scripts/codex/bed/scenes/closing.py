"""A client leaves in the middle of a turn: all goes on without it, unless it is stopped first. Everybody hears of that.

Relied on by crates/cm-daemon/src/chat/codex/left.rs, crates/cm-chat/src/codex/conversation/stop.rs,
crates/cm-daemon/src/codex/removal.rs, crates/cm-daemon/src/codex/threads.rs
"""
import os
import time

from bed.client import until
from bed.events import call, message
from bed.processes import table
from bed.scene import Scene

s = Scene("closing", model="gpt-5.5")
_, where = s.server()


def begin(name, second):
    """A turn whose first command naps; the model then wants `second`."""
    a = s.join(name, where)
    th = s.thread(a, approvalPolicy="on-request", sandbox="danger-full-access")
    s.model.reply(call("c1", "exec_command", {"cmd": f"echo x > {name}.txt; sleep 1.5", "yield_time_ms": 20000}))
    s.model.reply(call("c2", "exec_command", {"cmd": second, "yield_time_ms": 20000}))
    s.model.reply(message("all done", "m"))
    since, turn = s.say(a, th, "go", wait=False)
    a.until("item/started", since, where=lambda told: told["item"]["type"] == "commandExecution")
    until(lambda: os.path.exists(f"{name}.txt"))
    time.sleep(0.5)
    return a, th, turn


def state(name, th):
    """Another client, and what it finds: whether the conversation is at work, and its last turn."""
    b = s.join(name, where)
    page = {"limit": 1, "itemsView": "full"}
    r = b.result("thread/resume", {"threadId": th, "excludeTurns": True, "initialTurnsPage": page})
    last = r["initialTurnsPage"]["data"][0]
    return b, (r["thread"]["status"]["type"], last["status"], [i["type"] for i in last["items"]])


def ends(client):
    """How its turn and its commands ended, as far as it was told."""
    return ([p["turn"]["status"] for p in s.named(client, 0, "turn/completed")],
            [i["status"] for i in s.items(client, 0, "commandExecution")])


def naps():
    """How many of the first commands still run."""
    return sum(line == "sleep 1.5" for _, line in table().values())


s.step("the client just disappears")
a, th, turn = begin("gone", "echo x > second.txt")
a.end()
until(lambda: os.path.exists("second.txt") and not s.model.left())
time.sleep(1)
other, found = state("look", th)
s.same("the whole turn goes on with nobody there, and is in the history", found,
       ("idle", "completed", ["userMessage", "commandExecution", "commandExecution", "agentMessage"]))
s.model.clear()

s.step("a client that only unsubscribes")
a, th, turn = begin("unsub", "echo x > third.txt")
a.result("thread/unsubscribe", {"threadId": th})
other.until("thread/status/changed", 0, where=lambda p: p["threadId"] == th and p["status"]["type"] == "idle")
s.same("one that never opened the conversation hears that it is at work, and that it rests",
       [p["status"]["type"] for p in s.named(other, 0, "thread/status/changed") if p["threadId"] == th],
       ["active", "idle"])
s.check("the turn went on to its end", os.path.exists("third.txt") and not s.model.left())
s.same("whoever left is told no more of it", s.named(a, 0, "turn/completed"), [])
s.model.clear()

s.step("stop, clean, then leave")
a, th, turn = begin("proper", "echo x > fourth.txt")
a.result("turn/interrupt", {"threadId": th, "turnId": turn})
a.until("turn/completed")
s.same("a stop ends the turn, and leaves its command", (ends(a), naps()), ((["interrupted"], []), 1))
a.result("thread/backgroundTerminals/clean", {"threadId": th})
a.until("item/completed", where=lambda p: p["item"]["type"] == "commandExecution")
s.same("the clean-up ends that", (ends(a), naps()), ((["interrupted"], ["failed"]), 0))
a.ask("thread/unsubscribe", {"threadId": th})
a.ask("thread/loaded/list", {})
a.end()
time.sleep(1.5)
_, found = state("look2", th)
s.same("nothing goes on after that", (os.path.exists("fourth.txt"), found),
       (False, ("idle", "interrupted", ["userMessage", "commandExecution"])))
s.model.clear()

for method in ("thread/archive", "thread/delete"):
    s.step(f"{method} in the middle of a command")
    a, th, turn = begin(method[7:], "echo x > fifth.txt")
    a.result(method, {"threadId": th})
    time.sleep(0.3)
    s.same(f"{method} ends the command with the turn", naps(), 0)
    s.same("whoever has it open hears of the turn's end", ends(a)[0], ["interrupted"])
    s.check("everybody hears that it is gone", other.until(method + "d", where=lambda p: p["threadId"] == th))
    s.check("the model's next command never runs", not os.path.exists("fifth.txt"))
    s.model.clear()
s.end()
