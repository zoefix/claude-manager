"""Whether anything goes on in the service, which the app looks for before it changes the release under it: its own look
(`codex-busy`) beside the real server. A turn, a question to the person, a command left running and a sub-agent are
all something, a conversation that rests or failed is nothing. And whether a turn got through since a moment.

Relied on by crates/cm-instance/src/codex/codex-busy, crates/cm-instance/src/codex/renew.rs,
crates/cm-instance/src/codex/keep.rs
"""
import subprocess
import time

from bed.client import until
from bed.events import call, message
from bed.model import Reply, thread_of
from bed.scene import WORK, Scene

with open("/bed/service/codex-busy", encoding="utf-8") as file:
    LOOK = 'VERSION = "0"\n' + file.read()

s = Scene("busy", model="gpt-5.5")
_, path = s.server()
a = s.join("a", path)


def look(*more):
    """What it prints, or why it cannot tell. Each time a program of its own, as in an account."""
    done = subprocess.run(["python3", "-IS", "-c", LOOK, path, *more], capture_output=True, text=True, timeout=30)
    return done.stdout.strip() or done.stderr.strip()


def through(moment):
    return look("since", str(moment))


def works(thread, command, **more):
    """A turn that is at this command. Gives the notes from its beginning on, and its id."""
    s.model.reply(call("c1", "exec_command", {"cmd": command, "yield_time_ms": 20000, **more}))
    s.model.reply(message("done", "m1"))
    since, turn = s.say(a, thread, "work", wait=False)
    a.until("item/started", since, where=lambda told: told["item"]["type"] == "commandExecution")
    return since, turn


s.step("nothing goes on")
s.same("nobody ever said anything", (look(), through(0)), ("idle", "no"))
th = s.thread(a)
s.same("a conversation is open", look(), "idle")
begun = int(time.time()) - 1
s.model.reply(message("hello", "m0"))
s.say(a, th, "hi")
s.same("its turn is over, and got through", (look(), through(begun)), ("idle", "yes"))
time.sleep(1.1)  # it goes by whole seconds
since_then = int(time.time())
s.model.reply(Reply([], end="failed", error=("invalid_prompt", "no")))
_, ended = s.say(a, th, "again")
s.same("one that failed is nothing either, and did not get through", (ended["status"], look(), through(since_then)),
       ("failed", "idle", "no"))

s.step("something goes on")
since, turn = works(th, "until [ -e go ]; do sleep 0.1; done")
s.same("a command of a turn", look(), "busy")
a.result("turn/interrupt", {"threadId": th, "turnId": turn})
a.until("turn/completed", since)
with open(f"{WORK}/go", "w", encoding="utf-8"):
    pass
s.check("stopped, and the command over, nothing does", until(lambda: look() == "idle"))
s.same("one that was stopped did not get through", through(since_then), "no")

s.model.clear()
careful = s.thread(a, approvalPolicy="untrusted")
s.model.reply(call("c2", "exec_command", {"cmd": "touch asked"}))
s.model.reply(message("done", "m2"))
since, _ = s.say(a, careful, "ask me", wait=False)
question = a.question()
s.same("a question to the person", look(), "busy")
a.answer(question, {"decision": "decline"})
a.until("turn/completed", since)
s.same("answered, nothing does", look(), "idle")

since, _ = works(th, "sleep 600", yield_time_ms=250)
a.until("turn/completed", since)
s.same("a command left running once its turn is over", look(), "busy")
for left in a.result("thread/backgroundTerminals/list", {"threadId": th})["data"]:
    a.result("thread/backgroundTerminals/terminate", {"threadId": th, "processId": left["processId"]})
s.check("ended, nothing does", until(lambda: look() == "idle"))

lead = s.thread(a, model="gpt-6.2-sol")
spawn = {"task_name": "slow", "message": "Take your time", "fork_turns": "none"}
s.model.reply(call("s1", "spawn_agent", spawn, namespace="collaboration"), when=lambda body: thread_of(body) == lead)
s.model.reply(message("It is at it", "m3"), when=lambda body: thread_of(body) == lead)
s.model.reply(message(" ".join(["slow"] * 900), "m4", pause=0.02), when=lambda body: thread_of(body) != lead)
since, _ = s.say(a, lead, "have somebody else do it")
helper = a.until("turn/started", since, where=lambda told: told["threadId"] != lead)["params"]
s.same("a sub-agent, though the turn of the one that sent it is over", look(), "busy")
a.result("turn/interrupt", {"threadId": helper["threadId"], "turnId": helper["turn"]["id"]})
s.check("stopped, nothing does", until(lambda: look() == "idle"))

s.step("what the look leaves behind")
s.same("no conversation was opened for it", sorted(a.result("thread/loaded/list")["data"]),
       sorted([th, careful, lead, helper["threadId"]]))
s.same("the tool servers' settings are read again on its word", look("reload"), "")
s.end()
