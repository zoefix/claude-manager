"""What was said where the shared server had no part: a turn that `codex exec` runs, one that a server died on, and the
record of a long conversation from another computer, which can be read once somebody opened it, if not before.

Relied on by crates/cm-chat/src/codex/past/official.rs, crates/cm-chat/src/codex/ending.rs,
crates/cm-chat/src/codex/past/whole.rs, crates/cm-daemon/src/codex/kept/follow.rs
"""
import glob
import json
import os
import subprocess
import time
import uuid

from bed.events import call, message
from bed.scene import CODEX_HOME, WORK, Scene

WAIT = f"until [ -e {WORK}/go ]; do sleep 0.1; done"
MANY = 120
# With an end or without one; each is its own root.
FINE, DEAD = ("completed", True, True), ("interrupted", False, True)

s = Scene("history_elsewhere", model="gpt-5.5")
server, path = s.server()
line = s.join("line", path)


def page(thread, limit=100, view="notLoaded", cursor=None):
    params = {"threadId": thread, "limit": limit, "itemsView": view, **({"cursor": cursor} if cursor else {})}
    return line.result("thread/turns/list", params)


def ends(thread):
    """How each turn stands, the newest first: with an end or without one, and if it is its own root."""
    return [(turn["status"], turn["completedAt"] is not None, turn["rootTurnId"] == turn["id"])
            for turn in page(thread)["data"]]


def said(thread):
    """What the person said in each turn, the newest first."""
    first = [item for turn in page(thread, 5, "full")["data"] for item in turn["items"][:1]]
    return [item["content"][0]["text"] for item in first]


def loaded():
    return line.result("thread/loaded/list", {})["data"]


def changed(thread):
    """When the list says that it changed last."""
    params = {"modelProviders": [], "sourceKinds": ["exec"], "useStateDbOnly": True, "includedThreadIds": [thread]}
    return line.result("thread/list", params)["data"][0]["updatedAt"]


s.step("`codex exec` is at work")
s.model.reply(call("c1", "exec_command", {"cmd": WAIT, "yield_time_ms": 25000}))
s.model.reply(message("all done now", "m-exec"))
program = subprocess.Popen(
    ["codex", "exec", "--json", "--skip-git-repo-check", "--dangerously-bypass-approvals-and-sandbox", "do it"],
    text=True, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
told = (json.loads(each) for each in program.stdout)
elsewhere = next(each["thread_id"] for each in told if each["type"] == "thread.started")
s.check("it runs a command", any(each["type"] == "item.started" for each in told))
s.becomes("its turn can be read, and has no end", lambda: [[end[1:] for end in ends(elsewhere)], said(elsewhere)],
        [[(False, True)], ["do it"]])
before = changed(elsewhere)
time.sleep(1.1)
open(f"{WORK}/go", "w", encoding="utf-8").close()
s.check("it comes to its end", any(each["type"] == "turn.completed" for each in told))
s.becomes("then the turn has one", lambda: ends(elsewhere), [FINE])
s.becomes("and the list says that the conversation changed", lambda: changed(elsewhere) > before, True)
s.same("to read it did not open it", loaded(), [])
program.kill()

s.step("the server dies on a turn")
own = s.thread(line)
for words in ("one", "two"):
    s.model.reply(message(f"answer {words}", f"m-{words}"))
    s.say(line, own, words)
os.remove(f"{WORK}/go")
s.model.reply(call("c2", "exec_command", {"cmd": WAIT, "yield_time_ms": 25000}))
since, _ = s.say(line, own, "three", wait=False)
line.until("item/started", since, where=lambda p: p["item"]["type"] == "commandExecution")
s.becomes("what was said to it can be read while it goes on", lambda: said(own), ["three", "two", "one"])
server.kill(), server.wait(), line.end()
server, path = s.server()
line = s.join("later", path)
s.same("the turn is broken off, and has no end", [ends(own), said(own)], [[DEAD, FINE, FINE], ["three", "two", "one"]])
s.model.clear()
line.result("thread/resume", {"threadId": own, "excludeTurns": True})
s.model.reply(message("answer four", "m-four"))
s.say(line, own, "four")
s.becomes("it stays as it is when the conversation goes on", lambda: ends(own), [FINE, DEAD, FINE, FINE])

s.step("the record of a long conversation from another computer")
source = glob.glob(f"{CODEX_HOME}/sessions/*/*/*/rollout-*{own}.jsonl")[0]
lines = open(source, encoding="utf-8").read().splitlines()
starts = [place for place, each in enumerate(lines) if '"type":"task_started"' in each]
last = "\n".join(lines[starts[3]:])
turn = json.loads(lines[starts[3]])["payload"]["turn_id"]
copy = str(uuid.UUID(int=uuid.UUID(own).int ^ (1 << 20)))
made = lines[:starts[1]]
for number in range(MANY):
    later = str(uuid.UUID(int=uuid.UUID(turn).int + (number << 80)))
    made += last.replace(turn, later).replace('"four"', f'"number {number}"').splitlines()
with open(source.replace(own, copy), "w", encoding="utf-8") as file:
    for ordinal, each in enumerate(made):
        file.write(json.dumps({**json.loads(each.replace(own, copy)), "ordinal": ordinal}) + "\n")
if not page(copy)["data"]:
    # So does the app where there is nothing to read.
    line.result("thread/resume", {"threadId": copy, "excludeTurns": True, "approvalsReviewer": "user"})
    line.result("thread/unsubscribe", {"threadId": copy})
newest = [f"number {number}" for number in range(MANY - 1, MANY - 6, -1)]
s.same("it can be read, at the latest once somebody opened it and left again", said(copy), newest)
line.end(), server.terminate(), server.wait()
server, path = s.server()
line = s.join("last", path)
s.same("so it stays when the server starts again", [said(copy), loaded()], [newest, []])
first = page(copy)
s.same("a page has a hundred turns, the next one the others",
       [len(first["data"]), len(page(copy, cursor=first["nextCursor"])["data"])], [100, MANY + 1 - 100])
s.end()
