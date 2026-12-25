"""Which commands the stop button has to end: the app's rule, which needs nothing but the events, tried on six turns.

Relied on by crates/cm-chat/src/codex/waited.rs, crates/cm-chat/src/codex/conversation/stop.rs
"""
import subprocess
import time

from bed.client import until
from bed.events import call, custom, message, reasoning
from bed.scene import Scene

s = Scene("stop_rule", model="gpt-5.5")
_, path = s.server()
a = s.join("a", path)


def waited_for(notes, turn):
    """The commands of this turn that are not over and that the model has not left alone yet.

    Left alone: after it began, or was last looked at, the model thought or spoke and then used another tool.
    Commands of earlier turns never count. In doubt a command is waited for.
    """
    state = {}
    for note in notes:
        params = note.get("params") or {}
        if params.get("turnId") != turn:
            continue
        item, method = params.get("item") or {}, note["method"]
        if method == "item/commandExecution/terminalInteraction" and params["itemId"] in state:
            state[params["itemId"]] = "waited for"
        elif method == "item/completed" and item["type"] == "commandExecution":
            state.pop(item["id"], None)
        elif method == "item/started" and item["type"] in ("reasoning", "agentMessage"):
            state = {k: "spoken since" if v == "waited for" else v for k, v in state.items()}
        elif method == "item/started" and item["type"] != "userMessage":
            state = {k: "left alone" if v == "spoken since" else v for k, v in state.items()}
            if item["type"] == "commandExecution":
                state[item["id"]] = "waited for"
    return {k for k, v in state.items() if v != "left alone"}


def running():
    lines = subprocess.run(["ps", "-eo", "args"], capture_output=True, text=True).stdout.split("\n")
    return sorted(line.strip() for line in lines if line.strip().startswith("sleep "))


def command(call_id, words, wait=20000):
    return call(call_id, "exec_command", {"cmd": words, "yield_time_ms": wait})


def terminals(th):
    return a.result("thread/backgroundTerminals/list", {"threadId": th})["data"]


def stop(th, turn, since):
    """The whole stop button: the turn, then the commands it waited for. How the turn ended."""
    a.ask("turn/interrupt", {"threadId": th, "turnId": turn})
    ended = a.until("turn/completed", since, where=lambda p: p["turn"]["id"] == turn)
    ends = waited_for(a.notes[since:], turn)
    for terminal in terminals(th):
        if terminal["itemId"] in ends:
            a.ask("thread/backgroundTerminals/terminate", {"threadId": th, "processId": terminal["processId"]})
    time.sleep(0.3)
    return ended and ended["params"]["turn"]["status"]


def case(title, th, since, turn, runs, left):
    s.same(f"{title}: what runs", running(), runs)
    s.same(f"{title}: the stop comes while the turn runs", stop(th, turn, since), "interrupted")
    until(lambda: running() == left)
    s.same(f"{title}: what a stop leaves of it", running(), left)
    a.ask("thread/backgroundTerminals/clean", {"threadId": th})
    s.check(f"{title}: at the conversation's end nothing runs", until(lambda: not running()))
    s.model.clear()


s.step("a server, words, then another command")
th = s.thread(a)
s.model.reply(command("a1", "sleep 30.1", 300))
s.model.reply(message("the server is up", "m1"), command("b1", "sleep 30.2"))
since, turn = s.say(a, th, "go", wait=False)
until(lambda: len(running()) == 2)
time.sleep(0.4)
case("a server the model went on from", th, since, turn, ["sleep 30.1", "sleep 30.2"], left=["sleep 30.1"])

s.step("a long command it looks at again and again")
th = s.thread(a)
s.model.reply(command("a2", "sleep 31.1", 1500))
since, turn = s.say(a, th, "go", wait=False)
until(lambda: terminals(th))
session = int(terminals(th)[0]["processId"])
s.model.reply(reasoning("still at it", "r2"),
              call("p2", "write_stdin", {"session_id": session, "chars": "", "yield_time_ms": 20000}))
until(lambda: s.items(a, since, "reasoning"))
time.sleep(0.4)
case("a command it looks at", th, since, turn, ["sleep 31.1"], left=[])

s.step("a long command it only talks about")
th = s.thread(a)
s.model.reply(command("a3", "sleep 32.1", 300))
s.model.reply(message("this one takes a while as you can see and I will wait for it to be done", "m3", pause=0.2))
since, turn = s.say(a, th, "go", wait=False)
until(lambda: s.named(a, since, "item/agentMessage/delta"))
time.sleep(0.4)
case("a command it only talks about", th, since, turn, ["sleep 32.1"], left=[])

s.step("two at once from one program")
th = s.thread(a, model="gpt-6.2-sol")
s.model.reply(custom("x4", "exec", (
    "await Promise.all([\n"
    '  tools.exec_command({cmd: "sleep 33.1", yield_time_ms: 20000}), '
    'tools.exec_command({cmd: "sleep 33.2", yield_time_ms: 20000})]);')))
since, turn = s.say(a, th, "go", wait=False)
until(lambda: len(running()) == 2)
time.sleep(0.4)
case("two at once", th, since, turn, ["sleep 33.1", "sleep 33.2"], left=[])

s.step("a server of an earlier turn")
th = s.thread(a)
s.model.reply(command("a5", "sleep 34.1", 300))
s.model.reply(message("the server is up", "m5"))
s.say(a, th, "go")
s.model.reply(command("b5", "sleep 34.2"))
since, turn = s.say(a, th, "and now", wait=False)
until(lambda: len(running()) == 2)
time.sleep(0.4)
case("a server of an earlier turn", th, since, turn, ["sleep 34.1", "sleep 34.2"], left=["sleep 34.1"])

s.step("two in a row without a word between them: cannot be told from two at once")
th = s.thread(a)
s.model.reply(command("a6", "sleep 35.1", 300))
s.model.reply(command("b6", "sleep 35.2"))
since, turn = s.say(a, th, "go", wait=False)
until(lambda: len(running()) == 2)
time.sleep(0.4)
case("two in a row", th, since, turn, ["sleep 35.1", "sleep 35.2"], left=[])
s.end()
