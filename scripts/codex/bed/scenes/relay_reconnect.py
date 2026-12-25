"""Through our relay: the relay is killed in the middle of a turn, and with a question open; a new one takes over.

Relied on by crates/cm-daemon/src/chat/codex/lifecycle.rs, crates/cm-chat/src/codex/conversation/link.rs,
crates/cm-chat/src/codex/conversation/cards.rs, apps/desktop/guest/codex/relay.py
"""
import os
import signal
import time

from bed.client import until
from bed.events import call, message
from bed.scene import Scene
from bed.relay import project, relay, running, stop

s = Scene("relay_reconnect", model="gpt-5.5")
s.server()
folder = project("again")
a = relay(s, "a", folder)
th = s.thread(a, cwd=folder, approvalPolicy="untrusted", sandbox="workspace-write")


def killed(client):
    client.program.send_signal(signal.SIGKILL)
    client.program.wait()


s.step("killed while the answer comes")
s.model.reply(message(" ".join(f"w{i}" for i in range(120)), "m1", pause=0.02))
since, turn = s.say(a, th, "a long answer", wait=False)
a.until("item/agentMessage/delta", since)
killed(a)
time.sleep(0.4)
b = relay(s, "b", folder)
answer = b.result("thread/resume", {"threadId": th})
last = answer["thread"]["turns"][-1]
s.same("a turn runs on though its relay was killed", [answer["thread"]["status"]["type"], last["id"], last["status"]],
       ["active", turn, "inProgress"])
b.until("turn/completed", 0)
# Said to its end before the new one had joined, it is in the answer; else it comes.
taken_up = [item for item in last["items"] if item["type"] == "agentMessage"]
fulls = [item["text"] for item in taken_up + s.items(b, 0, "agentMessage")]
s.check("the new relay gives the whole answer", any(full.startswith("w0 ") and full.endswith("w119") for full in fulls))

s.step("killed while a question is open")
s.model.reply(call("k1", "exec_command", {"cmd": "echo yes > asked.txt"}))
s.model.reply(message("written", "m2"))
since, turn = s.say(b, th, "write it", wait=False)
question = b.question()
killed(b)
time.sleep(0.5)
c = relay(s, "c", folder)
c.result("thread/resume", {"threadId": th, "excludeTurns": True})
again = c.question()
s.same("an open question comes again to a new relay",
       again and [again["id"], again["params"]["itemId"]], [question["id"], "k1"])
c.answer(again, {"decision": "accept"})
ended = c.until("turn/completed", 0)
s.check("the answer that comes through the new relay counts",
        ended["params"]["turn"]["status"] == "completed" and os.path.exists(f"{folder}/asked.txt"))

s.step("killed in the middle of a command, which the new one stops")
s.model.reply(call("k2", "exec_command", {"cmd": "echo x > begun.txt; sleep 33.1", "yield_time_ms": 20000}))
s.model.reply(message("all done", "m3"))
since, turn = s.say(c, th, "a long command", wait=False)
c.answer(c.question(), {"decision": "accept"})
until(lambda: os.path.exists(f"{folder}/begun.txt"))
killed(c)
d = relay(s, "d", folder)
answer = d.result("thread/resume", {"threadId": th})
last = answer["thread"]["turns"][-1]
s.same("a turn runs on with its command though the relay was killed",
       [last["status"], [item["type"] for item in last["items"]]],
       ["inProgress", ["userMessage", "commandExecution"]])


def commands():
    return [each["itemId"] for each in d.result("thread/backgroundTerminals/list", {"threadId": th})["data"]]


# The server lists none in its first fifth of a second.
s.check("the command that runs is listed for the new relay", until(lambda: commands() == ["k2"]))
commands()
s.same("a stop ends the turn", stop(d, th, last["id"], 0), "interrupted")
s.check("a stop through the new relay ends the command", until(lambda: running("sleep 33.1") == 0))
s.end()
