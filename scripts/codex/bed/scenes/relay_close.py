"""Through our relay: a conversation ended in the middle of a turn. Nothing of it goes on, and it can be taken up again.

Relied on by crates/cm-daemon/src/chat/codex/lifecycle.rs, crates/cm-chat/src/codex/conversation/stop.rs,
apps/desktop/guest/codex/relay.py, apps/desktop/guest/codex/leftovers.py
"""
import os
import time

from bed.client import until
from bed.events import call, message
from bed.scene import Scene
from bed.relay import project, relay, running, stop

s = Scene("relay_close", model="gpt-5.5")
program, _ = s.server()


def begun(name, nap):
    folder = project(name)
    a = relay(s, name, folder)
    th = s.thread(a, cwd=folder, approvalPolicy="on-request", sandbox="workspace-write")
    s.model.reply(call("c1", "exec_command", {"cmd": f"echo x > begun.txt; {nap}", "yield_time_ms": 20000}))
    s.model.reply(call("c2", "exec_command", {"cmd": "echo x > second.txt"}))
    s.model.reply(message("all done", "m"))
    since, turn = s.say(a, th, "go", wait=False)
    # The command itself can be quicker than the word of it, and a stop between the two leaves none in the history.
    a.until("item/started", since, where=lambda told: told["item"]["type"] == "commandExecution")
    until(lambda: os.path.exists(f"{folder}/begun.txt"))
    return a, folder, th, since, turn


s.step("stopped, tidied, then its input closed at once")
a, folder, th, since, turn = begun("proper", "sleep 2.1")
s.same("a stop interrupts the turn", stop(a, th, turn, since), "interrupted")
s.same("the relay ends by itself, quietly", a.end(), (0, ""))
s.same("the command of a stopped turn is gone", running("sleep 2.1"), 0)
s.same("a stopped command leaves nothing of the sandbox in the project", sorted(os.listdir(folder)), ["begun.txt"])
asked = len(s.model.asked)
time.sleep(2.5)
s.check("after a stop the next command never runs", not os.path.exists(f"{folder}/second.txt"))
s.same("after a stop the model is not asked again", len(s.model.asked), asked)
s.check("the server stays when a conversation ends", program.poll() is None)
s.model.clear()

s.step("taken up again")
b = relay(s, "again", folder)
b.told("ready")
last = b.result("thread/resume", {"threadId": th})["thread"]["turns"][-1]
s.same("taken up again the conversation has the interrupted turn, with its command",
       [last["status"], [item["type"] for item in last["items"]]],
       ["interrupted", ["userMessage", "commandExecution"]])
s.model.reply(message("here again", "m2"))
_, done = s.say(b, th, "go on")
s.same("a conversation that was ended in the middle of a turn goes on", done["status"], "completed")

s.step("only its input closed, as when the app itself goes: the turn goes on without it")
a, folder, th, since, turn = begun("left", "sleep 2.2")
s.same("the relay ends by itself, quietly", a.end(), (0, ""))
s.check("with only the relay's input closed the turn goes on to its next command",
        until(lambda: os.path.exists(f"{folder}/second.txt")))
s.check("a turn that goes on alone leaves nothing of the sandbox in the project",
        until(lambda: sorted(os.listdir(folder)) == ["begun.txt", "second.txt"]))
s.end()
